#!/usr/bin/env python3
"""Sign in through the real login page in Chrome, as a person does from Claude.

The browser must follow the redirect back to the client after "Sign In and
Allow". A Content-Security-Policy `form-action` that does not allow the
callback origin makes Chrome block that redirect, so this test catches it.

Usage: python3 tests/e2e/oauth_e2e.py   (after: cargo build)
"""
import json, os, shutil, socket, subprocess, sys, tempfile, time, urllib.parse, urllib.request
from pathlib import Path

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
BIN = ROOT / "target" / "debug" / "chapter-view"
CALLBACKS = [
    "https://claude.ai/api/mcp/auth_callback",  # Claude (web, Desktop, mobile)
    "http://localhost:53682/callback",  # a native client on a loopback port (Claude Code)
]


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main() -> int:
    port = free_port()
    url = f"http://127.0.0.1:{port}"
    data = Path(tempfile.mkdtemp()) / "data.json"
    env = dict(os.environ, CHAPTER_VIEW_AUTH_SECRET="e2e-secret-e2e-secret-e2e-secret-012345", CHAPTER_VIEW_USERS="owner:correct-horse-battery", CHAPTER_VIEW_PUBLIC_URL=url)
    server = subprocess.Popen([str(BIN), "--http", "--port", str(port), "--data", str(data)], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    fails: list[str] = []

    def check(name, ok, detail=""):
        print(("  PASS " if ok else "  FAIL ") + name + ("" if ok else f" — {detail}"))
        if not ok:
            fails.append(name)

    try:
        for _ in range(100):
            try:
                urllib.request.urlopen(f"{url}/health", timeout=1)
                break
            except OSError:
                time.sleep(0.05)
        with sync_playwright() as pw:
            chrome = os.environ.get("PLAYWRIGHT_CHROME", shutil.which("google-chrome") or "")
            b = pw.chromium.launch(**({"executable_path": chrome} if chrome else {}), args=["--no-proxy-server", "--no-sandbox"])
            for callback in CALLBACKS:
                reg = urllib.request.Request(f"{url}/oauth/register", data=json.dumps({"client_name": "Claude", "redirect_uris": [callback]}).encode(), headers={"content-type": "application/json"})
                client_id = json.loads(urllib.request.urlopen(reg).read())["client_id"]
                q = urllib.parse.urlencode({"response_type": "code", "client_id": client_id, "redirect_uri": callback, "code_challenge": "x" * 43, "code_challenge_method": "S256", "state": "st"})
                ctx = b.new_context(viewport={"width": 390, "height": 844})
                page = ctx.new_page()
                violations: list[str] = []
                page.on("console", lambda m: "Content Security Policy" in m.text and violations.append(m.text))
                arrived: list[str] = []
                origin = callback.split("/", 3)[:3]

                def back_at_client(route, request):
                    arrived.append(request.url)
                    route.fulfill(status=200, content_type="text/html", body="<p>back at the client</p>")

                # Answer the callback here, so the test needs no network and no client.
                ctx.route("/".join(origin) + "/**", back_at_client)
                page.goto(f"{url}/oauth/authorize?{q}")
                page.fill("#u", "owner")
                page.fill("#p", "correct-horse-battery")
                page.click("button[type=submit]")
                try:
                    page.wait_for_url(callback + "?**", timeout=5000, wait_until="commit")
                except Exception:
                    pass
                got = arrived[0] if arrived else page.url
                params = urllib.parse.parse_qs(urllib.parse.urlparse(got).query)
                check(f"sign-in returns to {callback}", got.startswith(callback) and "code" in params and params.get("state") == ["st"], f"stayed on {page.url}; {violations[:1]}")
                check(f"no CSP violation ({callback})", not violations, violations[:1])
                ctx.close()
            b.close()
    finally:
        server.kill()
        server.wait()
    print(f"\n{'OK' if not fails else 'FAILED'}: {len(fails)} failed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
