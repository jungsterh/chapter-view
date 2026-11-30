#!/usr/bin/env python3
"""Smoke test against a running chapter-view server (for example the Railway one).

It runs the full flow that Claude uses, over Streamable HTTP:
initialize → tools/list → read the UI resource → save_plan → update_progress →
update_tickets → open → export → find → delete. It makes one test plan and
always deletes it at the end. It prints no URL and no secret.

Usage:
  CHAPTER_VIEW_URL=https://<host>/<secret-path> python3 scripts/smoke_test.py
  CHAPTER_VIEW_URL=... python3 scripts/smoke_test.py --wait-for-commit <sha>   # wait for a deploy first

When the server has login on, also set CHAPTER_VIEW_SMOKE_USER and
CHAPTER_VIEW_SMOKE_PASSWORD. The script then signs in with OAuth (the same
steps as Claude) before the test. Use a separate user for this, so the test
plan never goes into your own data.

Needs only the Python standard library.
"""

import argparse
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

EXPECTED_TOOLS = ["open", "save_plan", "update_progress", "update_tickets", "save_micro_app", "export", "find", "delete"]


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *a, **k):
        return None


def sign_in(mcp_url: str, user: str, password: str) -> str:
    """OAuth 2.1 with dynamic registration and PKCE, as Claude does it. Returns an access token."""
    import base64
    import hashlib
    import secrets

    try:
        urllib.request.urlopen(urllib.request.Request(mcp_url, data=b"{}", method="POST", headers={"content-type": "application/json"}), timeout=30)
        raise SystemExit("the server answered without login; unset CHAPTER_VIEW_SMOKE_USER")
    except urllib.error.HTTPError as e:
        challenge = e.headers.get("www-authenticate", "")
        if e.code != 401 or "resource_metadata=" not in challenge:
            raise SystemExit(f"expected 401 with resource_metadata, got {e.code}")
    prm_url = challenge.split('resource_metadata="', 1)[1].split('"', 1)[0]
    get = lambda u: json.loads(urllib.request.urlopen(u, timeout=30).read().decode())
    prm = get(prm_url)
    asm = get(prm["authorization_servers"][0].rstrip("/") + "/.well-known/oauth-authorization-server")
    redirect = "http://127.0.0.1/callback"
    reg = urllib.request.Request(asm["registration_endpoint"], data=json.dumps({"client_name": "smoke-test", "redirect_uris": [redirect]}).encode(), headers={"content-type": "application/json"})
    client_id = json.loads(urllib.request.urlopen(reg, timeout=30).read().decode())["client_id"]
    verifier = secrets.token_urlsafe(48)
    code_challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).rstrip(b"=").decode()
    form = urllib.parse.urlencode({"response_type": "code", "client_id": client_id, "redirect_uri": redirect, "code_challenge": code_challenge, "code_challenge_method": "S256", "state": "smoke", "resource": prm["resource"], "username": user, "password": password}).encode()
    opener = urllib.request.build_opener(NoRedirect)
    try:
        opener.open(urllib.request.Request(asm["authorization_endpoint"], data=form, headers={"content-type": "application/x-www-form-urlencoded"}), timeout=30)
        raise SystemExit("sign-in did not redirect (wrong user name or password?)")
    except urllib.error.HTTPError as e:
        if e.code not in (302, 303):
            raise SystemExit(f"sign-in failed with HTTP {e.code} (wrong user name or password?)")
        location = e.headers["location"]
    code = urllib.parse.parse_qs(urllib.parse.urlparse(location).query)["code"][0]
    body = urllib.parse.urlencode({"grant_type": "authorization_code", "code": code, "redirect_uri": redirect, "client_id": client_id, "code_verifier": verifier}).encode()
    tok = json.loads(urllib.request.urlopen(urllib.request.Request(asm["token_endpoint"], data=body, headers={"content-type": "application/x-www-form-urlencoded"}), timeout=30).read().decode())
    print("signed in with OAuth")
    return tok["access_token"]


class Client:
    def __init__(self, url: str, token: str | None = None):
        self.url = url
        self.token = token
        self.n = 0
        self.sid = None

    def rpc(self, method, params=None, notify=False):
        body = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            body["params"] = params
        if not notify:
            self.n += 1
            body["id"] = self.n
        req = urllib.request.Request(self.url, data=json.dumps(body).encode(), method="POST")
        req.add_header("content-type", "application/json")
        req.add_header("accept", "application/json, text/event-stream")
        req.add_header("mcp-protocol-version", "2025-06-18")
        if self.sid:
            req.add_header("mcp-session-id", self.sid)
        if self.token:
            req.add_header("authorization", f"Bearer {self.token}")
        with urllib.request.urlopen(req, timeout=30) as resp:
            self.sid = resp.headers.get("mcp-session-id") or self.sid
            text = resp.read().decode()
        if notify:
            return None
        try:
            return json.loads(text)
        except json.JSONDecodeError:
            for line in text.splitlines():
                data = line[5:].strip() if line.startswith("data:") else ""
                if data:
                    v = json.loads(data)
                    if v.get("id") == self.n:
                        return v
        raise RuntimeError(f"no JSON-RPC response for {method}")

    def tool(self, name, args):
        r = self.rpc("tools/call", {"name": name, "arguments": args})
        if "error" in r:
            raise RuntimeError(f"{name}: protocol error {r['error'].get('message')}")
        return r["result"]


def health_url(mcp_url: str) -> str:
    u = urllib.parse.urlparse(mcp_url)
    return f"{u.scheme}://{u.netloc}/health"


def wait_for_commit(mcp_url: str, sha: str, timeout_s: int) -> None:
    end = time.time() + timeout_s
    last = None
    while time.time() < end:
        try:
            with urllib.request.urlopen(health_url(mcp_url), timeout=10) as r:
                last = json.loads(r.read().decode()).get("commit")
            if last and (last.startswith(sha) or sha.startswith(last)):
                print(f"deploy ready: commit {last[:7]}")
                return
        except (urllib.error.URLError, json.JSONDecodeError, TimeoutError):
            pass
        time.sleep(10)
    raise SystemExit(f"timed out waiting for commit {sha[:7]} (last seen: {str(last)[:7]})")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--wait-for-commit")
    ap.add_argument("--wait-seconds", type=int, default=900)
    args = ap.parse_args()
    url = os.environ.get("CHAPTER_VIEW_URL", "").strip()
    if not url:
        print("CHAPTER_VIEW_URL is not set; nothing to test.")
        return 2
    if args.wait_for_commit:
        wait_for_commit(url, args.wait_for_commit, args.wait_seconds)

    fails: list[str] = []

    def check(name, ok, detail=""):
        print(("PASS " if ok else "FAIL ") + name + ("" if ok else f" — {detail}"))
        if not ok:
            fails.append(name)

    user = os.environ.get("CHAPTER_VIEW_SMOKE_USER", "").strip()
    token = sign_in(url, user, os.environ.get("CHAPTER_VIEW_SMOKE_PASSWORD", "")) if user else None
    c = Client(url, token)
    init = c.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {"extensions": {"io.modelcontextprotocol/ui": {"mimeTypes": ["text/html;profile=mcp-app"]}}}, "clientInfo": {"name": "smoke-test", "version": "1"}})
    check("initialize", init.get("result", {}).get("serverInfo", {}).get("name") == "chapter-view", str(init)[:200])
    c.rpc("notifications/initialized", notify=True)

    tools = c.rpc("tools/list", {})["result"]["tools"]
    model = [t["name"] for t in tools if t.get("_meta", {}).get("ui", {}).get("visibility") != ["app"]]
    check("8 tools for the model", model == EXPECTED_TOOLS, str(model))
    ui = c.rpc("resources/read", {"uri": "ui://chapter-view/app.html"})["result"]["contents"][0]
    check("UI resource is served", ui.get("mimeType") == "text/html;profile=mcp-app" and len(ui.get("text", "")) > 10000)

    title = f"chapter-view smoke test {time.strftime('%Y-%m-%d %H:%M:%S')}"
    key = None
    try:
        r = c.tool("save_plan", {"title": title, "kind": "project", "chapters": [{"title": "One", "sections": ["a", "b"]}, {"title": "Two"}], "createTickets": "sections"})
        key = r.get("structuredContent", {}).get("plan", {}).get("key")
        check("save_plan creates a plan", bool(key) and not r.get("isError"), str(r)[:200])
        r = c.tool("update_progress", {"plan": key, "chapter": 1, "completeSections": [1], "minutes": 5})
        check("update_progress (numbers for chapter and section)", not r.get("isError"), r["content"][0]["text"][:200])
        r = c.tool("update_tickets", {"plan": key, "create": [{"title": "smoke", "chapter": 2}], "update": [{"ticket": f"{key}-2", "status": "done"}]})
        check("update_tickets (create + update)", not r.get("isError"), r["content"][0]["text"][:200])
        r = c.tool("open", {"plan": key, "view": "board"})
        tickets = r.get("structuredContent", {}).get("tickets", [])
        check("open board shows 3 tickets, 2 done", len(tickets) == 3 and sum(t["status"] == "done" for t in tickets) == 2, str(len(tickets)))
        r = c.tool("export", {"plan": key, "format": "markdown"})
        check("export plan", "- [x] a" in r["content"][0]["text"])
        r = c.tool("find", {"query": "smoke test"})
        check("find", title in r["content"][0]["text"])
        r = c.tool("update_tickets", {"update": [{"ticket": f"{key}-999", "status": "done"}]})
        check("a bad ticket gives a clear tool error", r.get("isError") is True and "No ticket matches" in r["content"][0]["text"])
    finally:
        if key:
            r = c.tool("delete", {"kind": "plan", "ref": key})
            check("delete the test plan", not r.get("isError"), r["content"][0]["text"][:200])
    r = c.tool("find", {})
    check("test plan is gone", title not in r["content"][0]["text"])

    print(f"\n{'OK' if not fails else 'FAILED'}: {len(fails)} failed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
