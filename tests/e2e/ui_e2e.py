#!/usr/bin/env python3
"""Headless end-to-end test of the chapter-view widget.

It starts the Rust server over HTTP, serves a small MCP Apps test host
(ui/dist-host, built with `npm run build:host`), and drives Chrome with
Playwright. The host embeds the widget in a sandboxed iframe and talks to it
over the MCP Apps bridge, the same way Claude and ChatGPT do.

Usage:  python3 tests/e2e/ui_e2e.py [--bin target/debug/chapter-view] [--shots docs/screenshots]
Needs:  pip install playwright; a Chrome or Chromium (PLAYWRIGHT_CHROME or /usr/bin/google-chrome).
"""

import argparse
import functools
import http.server
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[2]

PLAN_MD = """# Learn Rust
A six-week plan from zero to async services.

## Getting Started
Install the toolchain and learn the basic syntax. Read [The Book](https://doc.rust-lang.org/book/).
- [x] Install rustup and cargo
- [ ] Variables, types and functions
- [ ] Control flow

## Ownership and Borrowing
The core idea of Rust.
- [ ] Ownership rules
- [ ] References and borrowing
- [ ] Slices

## Traits and Generics
- [ ] Defining traits
- [ ] Generic functions
- [ ] Trait objects

## Async Rust
- [ ] Futures
- [ ] Tokio runtime
"""

COUNTER_APP = """<!doctype html><html><head><style>
body{font-family:system-ui;display:grid;place-items:center;min-height:90vh;margin:0;background:#fafaf9}
button{font-size:18px;padding:10px 18px;border-radius:10px;border:1px solid #ccc;background:#fff;cursor:pointer}
h2{margin:0 0 12px}</style></head><body><div style="text-align:center">
<h2>Borrow Checker Quiz</h2><p id="q">Can you have two mutable references at once?</p>
<button id="b">Show answer</button><p id="a" hidden>No. One mutable reference, or many shared ones.</p>
<p>Clicks: <span id="n">0</span></p></div>
<script>let n=0;b.onclick=()=>{n++;document.getElementById('n').textContent=n;a.hidden=false}</script></body></html>"""

SVG_APP = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 120"><rect x="10" y="20" width="90" height="60" rx="8" fill="#e0f2fe" stroke="#0284c7"/><text x="55" y="55" text-anchor="middle" font-family="sans-serif" font-size="12">Owner</text><path d="M100 50 H200" stroke="#555" marker-end="url(#a)"/><defs><marker id="a" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto"><path d="M0 0 L10 5 L0 10z"/></marker></defs><rect x="210" y="20" width="90" height="60" rx="8" fill="#dcfce7" stroke="#16a34a"/><text x="255" y="55" text-anchor="middle" font-family="sans-serif" font-size="12">Borrower</text></svg>"""

NOTES_MD = "# Ownership cheat sheet\n\n- Each value has **one** owner.\n- `&T` = shared borrow, `&mut T` = unique borrow.\n\n| Rule | Why |\n|---|---|\n| One owner | No double free |\n"


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Mcp:
    """Tiny JSON-RPC client over Streamable HTTP (for seeding and checking data)."""

    def __init__(self, url: str):
        self.url = url
        self.sid = None
        self.n = 0
        r = self.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "1"}})
        assert r["result"]["serverInfo"]["name"] == "chapter-view"
        self.rpc("notifications/initialized", None, notify=True)

    def rpc(self, method, params, notify=False):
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
        with urllib.request.urlopen(req, timeout=20) as resp:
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
        raise RuntimeError(f"no response: {text[:300]}")

    def tool(self, name, args):
        r = self.rpc("tools/call", {"name": name, "arguments": args})
        res = r["result"]
        if res.get("isError"):
            raise RuntimeError(f"{name}: {res['content'][0]['text']}")
        return res


TIMER_APP = """<!doctype html><html><body style="font-family:system-ui;display:grid;place-items:center;min-height:90vh">
<div style="text-align:center"><h2>Pomodoro Timer</h2><p id="t">25:00</p><button id="s">Start</button></div>
<script>let n=1500,i;s.onclick=()=>{clearInterval(i);i=setInterval(()=>{n--;t.textContent=String(Math.floor(n/60)).padStart(2,'0')+':'+String(n%60).padStart(2,'0')},1000)}</script></body></html>"""


def seed(m: "Mcp") -> str:
    """Fill a fresh server with demo data: a study plan (LR), a project plan (WEB) and
    micro apps. Returns the quiz micro app id."""
    m.tool("save_plan", {"source": PLAN_MD, "tags": ["rust", "backend"]})
    m.tool("save_plan", {"title": "Portfolio Website", "kind": "project", "key": "WEB", "description": "Personal site with a blog and project pages.",
                           "chapters": [{"title": "Design", "sections": ["Wireframes", "Color palette"]},
                                        {"title": "Build", "sections": ["Page layout", "Blog engine", "Contact form"]},
                                        {"title": "Launch", "sections": ["Domain and hosting", "Analytics"]}],
                           "createTickets": "sections"})
    m.tool("update_progress", {"plan": "LR", "chapter": 2, "completeSections": [1], "appendNote": "Moves transfer ownership; Copy types are copied."})
    m.tool("update_progress", {"plan": "WEB", "chapter": 1, "completeSections": [1]})
    m.tool("update_tickets", {"update": [{"ticket": "WEB-2", "status": "in progress"}, {"ticket": "WEB-3", "status": "review", "priority": "high", "labels": ["mobile"]}]})
    m.tool("update_tickets", {"plan": "WEB", "create": [{"title": "Fix broken nav on small screens", "type": "bug", "priority": "highest", "chapter": 2, "due": "2026-12-05"}]})
    m.tool("update_progress", {"plan": "LR", "chapter": 1, "minutes": 45})
    m.tool("update_progress", {"plan": "LR", "chapter": 2, "minutes": 30, "timeNote": "borrowing"})
    quiz = m.tool("save_micro_app", {"title": "Borrow Checker Quiz", "content": COUNTER_APP, "plan": "LR", "chapter": "2", "tags": ["quiz"], "description": "Quick self-test on references."})
    quiz_id = quiz["structuredContent"]["app"]["id"]
    m.tool("save_micro_app", {"title": "Ownership Diagram", "content": SVG_APP, "plan": "LR", "chapter": "2", "pinned": True})
    m.tool("save_micro_app", {"title": "Ownership Cheat Sheet", "content": NOTES_MD, "plan": "LR", "chapter": "Ownership"})
    m.tool("save_micro_app", {"title": "Pomodoro Timer", "content": TIMER_APP, "description": "25-minute focus timer."})
    return quiz_id


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", default=str(ROOT / "target" / "debug" / "chapter-view"))
    ap.add_argument("--shots", default=str(ROOT / "docs" / "screenshots"))
    ap.add_argument("--chrome", default=os.environ.get("PLAYWRIGHT_CHROME", shutil.which("google-chrome") or shutil.which("chromium") or ""))
    args = ap.parse_args()

    host_dir = ROOT / "ui" / "dist-host"
    if not (host_dir / "index.html").exists():
        print("Build the test host first: (cd ui && npm run build:host)", file=sys.stderr)
        return 2
    shots = Path(args.shots)
    shots.mkdir(parents=True, exist_ok=True)

    tmp = Path(tempfile.mkdtemp(prefix="cv-e2e-"))
    mcp_port, host_port = free_port(), free_port()
    host_origin = f"http://127.0.0.1:{host_port}"
    server = subprocess.Popen(
        [args.bin, "--http", "--port", str(mcp_port), "--data", str(tmp / "data.json"), "--cors", host_origin],
        stderr=subprocess.PIPE,
        text=True,
    )
    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *a, **k):
            pass

    handler = functools.partial(Quiet, directory=str(host_dir))
    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", host_port), handler)
    threading.Thread(target=httpd.serve_forever, daemon=True).start()

    failures: list[str] = []
    passed: list[str] = []

    def check(name, cond, detail=""):
        (passed if cond else failures).append(name if cond else f"{name}: {detail}")
        print(("  PASS " if cond else "  FAIL ") + name + ("" if cond else f" — {detail}"))

    try:
        for _ in range(100):
            try:
                urllib.request.urlopen(f"http://127.0.0.1:{mcp_port}/health", timeout=1)
                break
            except Exception:
                time.sleep(0.1)
        mcp_url = f"http://127.0.0.1:{mcp_port}/mcp"
        m = Mcp(mcp_url)

        quiz_id = seed(m)
        check("seed data through HTTP", True)

        with sync_playwright() as pw:
            launch = {"headless": True, "args": ["--no-proxy-server", "--no-sandbox"]}
            if args.chrome:
                launch["executable_path"] = args.chrome
            browser = pw.chromium.launch(**launch)
            console_errors: list[str] = []

            def open_view(tool, targs=None, theme="light", width=880, csp=True, mobile=False):
                if mobile:
                    ctx = browser.new_context(viewport={"width": width, "height": 844}, device_scale_factor=3, is_mobile=True, has_touch=True, color_scheme=theme)
                else:
                    ctx = browser.new_context(viewport={"width": width + 40, "height": 900}, device_scale_factor=2, color_scheme=theme)
                page = ctx.new_page()
                page.on("console", lambda msg: msg.type == "error" and console_errors.append(f"[{tool}] {msg.text}"))
                page.on("pageerror", lambda e: console_errors.append(f"[{tool}] pageerror {e}"))
                q = urllib.parse.urlencode({"mcp": mcp_url, "tool": tool, "args": json.dumps(targs or {}), "theme": theme, "width": width, "csp": "1" if csp else "0", "mobile": "1" if mobile else "0"})
                page.goto(f"{host_origin}/index.html?{q}")
                page.wait_for_function("window.__host && (window.__host.ready || window.__host.error)", timeout=20000)
                err = page.evaluate("window.__host.error")
                if err:
                    raise RuntimeError(f"host error for {tool}: {err}")
                frame = page.frame_locator("#frame")
                return ctx, page, frame

            def drag(page, src, dst):
                # Real mouse steps, like a user. (HTML5 drag needs several moves.)
                a, b_ = src.bounding_box(), dst.bounding_box()
                page.mouse.move(a["x"] + a["width"] / 2, a["y"] + 20)
                page.mouse.down()
                for i in range(1, 11):
                    page.mouse.move(a["x"] + a["width"] / 2 + (b_["x"] + 40 - a["x"] - a["width"] / 2) * i / 10, a["y"] + 20 + (b_["y"] + 60 - a["y"] - 20) * i / 10)
                    page.wait_for_timeout(30)
                page.mouse.up()
                page.wait_for_timeout(900)

            def shot(page, name):
                page.wait_for_timeout(350)
                h = page.evaluate("window.__host.height") or 600
                page.set_viewport_size({"width": page.viewport_size["width"], "height": min(max(int(h) + 20, 400), 2600)})
                page.wait_for_timeout(150)
                page.locator("#frame").screenshot(path=str(shots / f"{name}.png"))

            # ---------------- plan list (2 plans, none named)
            print("plan list")
            ctx, page, f = open_view("open")
            expect(f.get_by_role("heading", name="Your Plans")).to_be_visible()
            expect(f.get_by_text("Learn Rust").first).to_be_visible()
            expect(f.get_by_text("Portfolio Website").first).to_be_visible()
            expect(f.get_by_role("button", name="Apps Without a Plan")).to_be_visible()
            check("no plan named and 2 plans: the plan list shows", True)
            check("auto-resize reports height", page.evaluate("window.__host.height") > 200, str(page.evaluate("window.__host.height")))
            check("view tells the model what is shown", any("plan list" in json.dumps(x) for x in page.evaluate("window.__host.modelContext")))
            shot(page, "01-plan-list")

            # Claude integration: display modes, app tools, live refresh.
            caps = page.evaluate("window.__bridge.getAppCapabilities()")
            check("view offers inline and fullscreen (side panel)", set(caps.get("availableDisplayModes", [])) >= {"inline", "fullscreen"}, json.dumps(caps))
            names = page.evaluate("window.__bridge.listTools({}).then(r => r.tools.map(t => t.name))")
            check("view offers app tools to Claude", names == ["show_view", "refresh_view", "get_view_state"], str(names))
            r = page.evaluate("window.__bridge.callTool({ name: 'show_view', arguments: { view: 'board', plan: 'WEB' } })")
            expect(f.get_by_role("region", name="Backlog column", exact=False)).to_be_visible()
            check("app tool show_view switches the open view", "board" in json.dumps(r).lower(), json.dumps(r)[:200])
            page.evaluate("window.__bridge.callTool({ name: 'show_view', arguments: { view: 'plan', plan: 'WEB', tab: 'board', filter: 'bug' } })")
            expect(f.locator("[data-ticket]")).to_have_count(1)
            check("show_view with a tab keeps the board filter", True)
            page.evaluate("window.__bridge.callTool({ name: 'show_view', arguments: { view: 'board', plan: 'WEB' } })")
            expect(f.locator("[data-ticket]")).not_to_have_count(1)
            r = page.evaluate("window.__bridge.callTool({ name: 'get_view_state', arguments: {} })")
            check("app tool get_view_state reports plan and tab", "Portfolio Website" in json.dumps(r) and "Board tab" in json.dumps(r), json.dumps(r)[:200])
            r = page.evaluate("window.__bridge.callTool({ name: 'show_view', arguments: { view: 'plan' } })")
            check("app tool explains bad input", r.get("isError") is True and "Give plan" in json.dumps(r), json.dumps(r)[:200])
            m.tool("update_tickets", {"plan": "WEB", "create": [{"title": "Added by Claude while the view is open", "status": "backlog"}]})
            expect(f.get_by_text("Added by Claude while the view is open")).to_be_visible(timeout=25000)
            check("open view picks up server changes by itself", True)
            f.get_by_role("tab", name="Milestones").click()
            r = page.evaluate("window.__bridge.callTool({ name: 'get_view_state', arguments: {} })")
            check("switching a tab tells Claude", "Milestones tab" in json.dumps(r), json.dumps(r)[:200])

            # Plan menu: switch plan, all plans, backup.
            f.get_by_role("button", name="Plan: WEB", exact=False).click()
            f.get_by_role("menuitem", name="Learn Rust").click()
            expect(f.get_by_role("tab", name="Chapters")).to_be_visible()
            check("plan menu switches to another plan", f.get_by_role("tab", name="Board").count() == 0)
            f.get_by_role("button", name="Plan: LR", exact=False).click()
            f.get_by_role("menuitem", name="Download Backup").click()
            page.wait_for_timeout(500)
            dl = json.dumps(page.evaluate("window.__host.downloads"))
            check("Download Backup (plan menu) gives a full JSON backup", "chapter-view-backup-" in dl and "Borrow Checker Quiz" in dl and "Clicks:" in dl, dl[:200])
            f.get_by_role("button", name="Plan: LR", exact=False).click()
            f.get_by_role("menuitem", name="All Plans").click()
            expect(f.get_by_role("heading", name="Your Plans")).to_be_visible()
            f.get_by_role("button", name="Portfolio Website", exact=False).click()
            expect(f.get_by_role("tab", name="Board", selected=True)).to_be_visible()
            check("plan list row opens a project plan on its board", "ui_view" in page.evaluate("window.__host.toolCalls"))
            ctx.close()

            # ---------------- study plan
            print("study plan")
            ctx, page, f = open_view("open", {"plan": "LR", "chapter": "2"})
            expect(f.get_by_role("heading", name="Learn Rust")).to_be_visible()
            expect(f.get_by_text("References and borrowing")).to_be_visible()
            tabs = f.get_by_role("tab").all_inner_texts()
            check("study plan tabs: Chapters, Apps, Original, Time Log", [t.split("\n")[0].strip().rstrip("0123456789").strip() for t in tabs] == ["Chapters", "Apps", "Original", "Time Log"], str(tabs))
            shot(page, "02-plan-chapters")
            f.get_by_label("References and borrowing").click()
            page.wait_for_function("window.__host.toolCalls.filter(n => n === 'update_progress').length >= 1", timeout=10000)
            page.wait_for_timeout(400)
            plan = m.tool("open", {"plan": "LR"})["structuredContent"]
            sec = next(x for x in plan["chapters"][1]["sections"] if x["title"] == "References and borrowing")
            check("ticking a section saves it", sec["done"] is True, json.dumps(sec))
            f.locator("li", has_text="Ownership and Borrowing").get_by_role("button", name="Study With Assistant").first.click()
            page.wait_for_timeout(300)
            msgs = page.evaluate("window.__host.messages")
            check("'Study With Assistant' sends a chat message", any("Ownership and Borrowing" in json.dumps(x) for x in msgs), json.dumps(msgs)[:200])
            f.get_by_role("link", name="The Book").click()
            page.wait_for_timeout(200)
            check("resource links open through the host", "https://doc.rust-lang.org/book/" in page.evaluate("window.__host.links"))
            f.get_by_role("tab", name="Original").click()
            expect(f.get_by_role("tabpanel", name="Original").get_by_text("A six-week plan from zero to async services.")).to_be_visible()
            shot(page, "03-plan-original")
            f.get_by_role("tab", name="Apps").click()
            expect(f.get_by_role("heading", name="Chapter 2: Ownership and Borrowing")).to_be_visible()
            check("Apps tab groups micro apps by chapter", f.get_by_text("Pomodoro Timer").count() == 0)
            page.evaluate("window.__bridge.callTool({ name: 'show_view', arguments: { view: 'apps', plan: 'LR', query: 'diagram' } })")
            expect(f.get_by_role("button", name="Borrow Checker Quiz", exact=True)).to_have_count(0)
            expect(f.get_by_label("Search micro apps")).to_have_value("diagram")
            check("a new apps search from Claude updates the open Apps tab, and the search box shows", True)
            f.get_by_label("Search micro apps").fill("")
            shot(page, "06-plan-apps")
            f.get_by_role("button", name="Borrow Checker Quiz", exact=True).click()
            inner = f.frame_locator("iframe[title='Borrow Checker Quiz']")
            expect(inner.get_by_text("Can you have two mutable references at once?")).to_be_visible(timeout=10000)
            f.get_by_role("button", name="Close", exact=True).click()
            expect(f.get_by_role("tab", name="Apps", selected=True)).to_be_visible()
            check("a micro app opens on top and closes back to the Apps tab", True)
            ctx.close()

            # ---------------- project plan: board and milestones
            print("board")
            ctx, page, f = open_view("open", {"plan": "WEB"}, width=1100)
            expect(f.get_by_role("region", name="Backlog column", exact=False).first).to_be_visible()
            tabs = f.get_by_role("tab").all_inner_texts()
            check("project plan tabs: Board, Milestones, Apps, Original", [t.strip() for t in tabs] == ["Board", "Milestones", "Apps", "Original"], str(tabs))
            shot(page, "04-board")
            f.get_by_role("button", name="Export Markdown").click()
            page.wait_for_timeout(500)
            dl = json.dumps(page.evaluate("window.__host.downloads"))
            check("Export Markdown downloads the plan as a .md file", "WEB-portfolio-website.md" in dl and "- [x] Wireframes" in dl and "WEB-8 [To Do]" in dl, dl[:300])
            card = f.locator("[data-ticket]", has_text="Blog engine").locator("button").first
            card.focus()
            page.keyboard.press("Alt+ArrowRight")
            page.wait_for_timeout(800)
            board = m.tool("open", {"plan": "WEB"})["structuredContent"]
            t = next(x for x in board["tickets"] if x["title"] == "Blog engine")
            check("keyboard Alt+→ moves a ticket", t["status"] == "todo", t["status"])

            f.get_by_label("Filter tickets").fill("bug")
            expect(f.locator("[data-ticket]")).to_have_count(1)
            check("board filter works in the view", True)
            f.get_by_role("button", name="Clear Filter").click()

            f.locator("[data-ticket]", has_text="Fix broken nav").locator("button").first.click()
            expect(f.get_by_role("dialog")).to_be_visible()
            f.get_by_label("Title").fill("Fix broken nav on small screens (menu)")
            page.wait_for_timeout(200)
            shot(page, "05-ticket-editor")
            f.get_by_role("button", name="Save Ticket").click()
            page.wait_for_timeout(800)
            board = m.tool("open", {"plan": "WEB"})["structuredContent"]
            check("ticket editor saves changes", any(x["title"].endswith("(menu)") for x in board["tickets"]))

            f.get_by_role("button", name="New Ticket").click()
            f.get_by_role("button", name="Create Ticket").click()
            expect(f.get_by_text("Enter a title for the ticket.")).to_be_visible()
            check("empty title shows an inline error", True)
            page.keyboard.press("Escape")
            page.wait_for_timeout(300)
            # Drag and drop. Headless Chrome cannot finish a native drag inside a
            # sandboxed (opaque-origin) iframe, so dispatch the same DragEvents the
            # browser would send. This runs the widget's real handlers.
            src = f.locator("[data-ticket]", has_text="Contact form")
            src.evaluate("""(el) => {
              const dt = new DataTransfer()
              const lane = [...document.querySelectorAll('section')].find(s => (s.getAttribute('aria-label')||'').startsWith('In Progress column')).querySelector('div.flex.min-h-12')
              const r = lane.getBoundingClientRect()
              const opts = (x, y) => ({ bubbles: true, cancelable: true, dataTransfer: dt, clientX: x, clientY: y })
              el.dispatchEvent(new DragEvent('dragstart', opts(0, 0)))
              return new Promise(res => setTimeout(() => {
                lane.dispatchEvent(new DragEvent('dragenter', opts(r.x + 20, r.bottom - 2)))
                lane.dispatchEvent(new DragEvent('dragover', opts(r.x + 20, r.bottom - 2)))
                setTimeout(() => {
                  lane.dispatchEvent(new DragEvent('drop', opts(r.x + 20, r.bottom - 2)))
                  el.dispatchEvent(new DragEvent('dragend', opts(0, 0)))
                  res(true)
                }, 50)
              }, 50))
            }""")
            page.wait_for_timeout(900)
            board = m.tool("open", {"plan": "WEB"})["structuredContent"]
            t = next(x for x in board["tickets"] if x["title"] == "Contact form")
            check("drag and drop moves a ticket (saved on server)", t["status"] == "in_progress", t["status"])

            f.get_by_role("tab", name="Milestones").click()
            design = f.locator("li", has_text="Design").first
            expect(design.get_by_text("WEB-2")).to_be_visible()
            check("milestones show their tickets", True)
            shot(page, "19-milestones")
            f.get_by_label("Color palette").click()
            page.wait_for_timeout(900)
            board = m.tool("open", {"plan": "WEB"})["structuredContent"]
            t = next(x for x in board["tickets"] if x["title"] == "Color palette")
            check("ticking a milestone section moves its ticket to Done", t["status"] == "done", t["status"])
            ctx.close()

            # ---------------- apps without a plan, and the viewer
            print("apps")
            ctx, page, f = open_view("open", {"view": "apps"})
            expect(f.get_by_role("heading", name="Apps Without a Plan")).to_be_visible()
            expect(f.get_by_text("Pomodoro Timer")).to_be_visible()
            check("apps without a plan are listed", f.get_by_text("Borrow Checker Quiz").count() == 0)
            ctx.close()

            print("viewer")
            ctx, page, f = open_view("open", {"view": "app", "app": quiz_id})
            inner = f.frame_locator("iframe[title='Borrow Checker Quiz']")
            expect(inner.get_by_text("Can you have two mutable references at once?")).to_be_visible(timeout=10000)
            inner.get_by_role("button", name="Show answer").click()
            expect(inner.get_by_text("Clicks: 1")).to_be_visible()
            check("saved HTML micro app runs inside the widget (strict CSP)", True)
            check("model-facing result omits source; view loads it", "ui_view" in page.evaluate("window.__host.toolCalls"))
            shot(page, "07-micro-app")
            f.get_by_role("button", name="Download").click()
            page.wait_for_timeout(300)
            dl = page.evaluate("window.__host.downloads")
            check("download goes through the host", len(dl) == 1 and "Borrow-Checker-Quiz.html" in json.dumps(dl), json.dumps(dl)[:200])
            ctx.close()

            ctx, page, f = open_view("open", {"view": "app", "app": "Ownership Diagram"})
            inner = f.frame_locator("iframe[title='Ownership Diagram']")
            expect(inner.locator("svg text", has_text="Borrower")).to_be_visible(timeout=10000)
            check("SVG micro app renders", True)
            ctx.close()

            ctx, page, f = open_view("open", {"view": "app", "app": "Ownership Cheat Sheet"})
            inner = f.frame_locator("iframe[title='Ownership Cheat Sheet']")
            expect(inner.get_by_role("table")).to_be_visible(timeout=10000)
            check("markdown micro app renders (with table)", True)
            ctx.close()

            # ---------------- dark theme + narrow width
            print("dark")
            ctx, page, f = open_view("open", theme="dark")
            expect(f.get_by_role("heading", name="Your Plans")).to_be_visible()
            theme = f.locator("html").get_attribute("data-theme")
            check("host dark theme is applied", theme == "dark", str(theme))
            shot(page, "08-plans-dark")
            ctx.close()
            ctx, page, f = open_view("open", {"plan": "WEB"}, theme="dark", width=1100)
            expect(f.get_by_role("region", name="Backlog column", exact=False).first).to_be_visible()
            shot(page, "09-board-dark")
            ctx.close()
            ctx, page, f = open_view("open", {"plan": "WEB", "view": "milestones"}, width=420)
            expect(f.get_by_role("heading", name="Portfolio Website")).to_be_visible()
            shot(page, "10-plan-narrow")
            ctx.close()

            # ---------------- phone (390 px, touch)
            print("phone")

            def no_overflow(f, name):
                extra = f.locator("html").evaluate("el => el.scrollWidth - el.clientWidth")
                check(f"{name}: no sideways scroll on a phone", extra <= 1, f"{extra}px too wide")

            ctx, page, f = open_view("open", width=390, mobile=True)
            expect(f.get_by_role("heading", name="Your Plans")).to_be_visible()
            no_overflow(f, "plan list")
            shot(page, "11-phone-plans")
            ctx.close()

            ctx, page, f = open_view("open", {"plan": "LR", "chapter": "2"}, width=390, mobile=True)
            expect(f.get_by_role("heading", name="Learn Rust")).to_be_visible()
            no_overflow(f, "plan")
            h = f.get_by_role("combobox", name="Status of chapter 2").filter(visible=True).bounding_box()
            check("chapter status control is usable on a phone", h is not None and h["height"] >= 36, str(h))
            shot(page, "12-phone-plan")
            ctx.close()

            ctx, page, f = open_view("open", {"plan": "WEB"}, width=390, mobile=True)
            expect(f.get_by_role("navigation", name="Columns")).to_be_visible()
            no_overflow(f, "board")
            shot(page, "13-phone-board")
            f.get_by_role("navigation", name="Columns").get_by_role("button", name="Done").tap()
            page.wait_for_timeout(600)
            done_box = f.get_by_role("region", name="Done column", exact=False).bounding_box()
            check("column chips scroll the board to a column", done_box is not None and done_box["x"] >= 0 and done_box["x"] + done_box["width"] <= 392, str(done_box))
            f.get_by_role("navigation", name="Columns").get_by_role("button", name="Backlog").tap()
            page.wait_for_timeout(600)
            f.get_by_role("button", name="Move WEB-7").tap()
            f.get_by_role("menuitem", name="Review").tap()
            page.wait_for_timeout(900)
            board = m.tool("open", {"plan": "WEB"})["structuredContent"]
            t = next(x for x in board["tickets"] if x["key"] == "WEB-7")
            check("touch 'Move' menu moves a ticket", t["status"] == "review", t["status"])
            f.locator("[data-ticket]", has_text="Domain and hosting").locator("button").first.tap()
            expect(f.get_by_role("dialog")).to_be_visible()
            sheet = f.get_by_role("dialog").bounding_box()
            check("ticket editor fills the phone width", sheet is not None and sheet["width"] >= 380, str(sheet))
            shot(page, "14-phone-ticket")
            ctx.close()

            ctx, page, f = open_view("open", {"view": "app", "app": quiz_id}, width=390, mobile=True)
            inner = f.frame_locator("iframe[title='Borrow Checker Quiz']")
            inner.get_by_role("button", name="Show answer").tap()
            expect(inner.get_by_text("Clicks: 1")).to_be_visible()
            no_overflow(f, "micro app")
            shot(page, "15-phone-micro-app")
            ctx.close()

            ctx, page, f = open_view("open", {"plan": "LR", "view": "apps"}, width=390, mobile=True, theme="dark")
            expect(f.get_by_text("Borrow Checker Quiz")).to_be_visible()
            no_overflow(f, "apps tab")
            shot(page, "16-phone-apps-dark")
            ctx.close()

            browser.close()

        # A stateless server answers the client's optional GET event stream with 405, as the
        # MCP spec allows. The client then works without it, so that one note is expected.
        real_errors = [e for e in console_errors if "favicon" not in e and "405 (Method Not Allowed)" not in e]
        check("no console errors in host or widget", not real_errors, "\n    ".join(real_errors[:10]))
    except Exception as e:  # noqa: BLE001
        failures.append(f"exception: {e}")
        print(f"  FAIL exception: {e}")
    finally:
        httpd.shutdown()
        server.terminate()
        try:
            server.wait(timeout=5)
        except subprocess.TimeoutExpired:
            server.kill()
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"\n{len(passed)} passed, {len(failures)} failed")
    for f_ in failures:
        print(f"  - {f_}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
