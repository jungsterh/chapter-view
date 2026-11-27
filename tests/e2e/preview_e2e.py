#!/usr/bin/env python3
"""Test the stand-alone preview page (ui/dist-preview/index.html) as a phone.

Usage: python3 tests/e2e/preview_e2e.py   (after: cd ui && npm run build && npm run build:preview)
"""
import functools, http.server, os, shutil, sys, tempfile, threading
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[2]
SHOTS = ROOT / "docs" / "screenshots"
# A policy like the artifact viewer's: inline scripts, a few CDNs, no fetch to other hosts.
CSP = ("default-src 'none'; script-src 'unsafe-inline' https://cdnjs.cloudflare.com https://cdn.jsdelivr.net https://unpkg.com https://cdn.tailwindcss.com; "
       "style-src 'unsafe-inline' https://fonts.googleapis.com; font-src https://fonts.gstatic.com data:; img-src data: blob:; connect-src 'none'; frame-src 'self' about: data: blob:")


def main() -> int:
    src = ROOT / "ui" / "dist-preview" / "index.html"
    tmp = Path(tempfile.mkdtemp())
    (tmp / "index.html").write_text(src.read_text().replace("<head>", f'<head><meta http-equiv="Content-Security-Policy" content="{CSP}">', 1))

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def log_message(self, *a):
            pass

    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(tmp)))
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{httpd.server_address[1]}/index.html"
    fails, errors = [], []

    def check(name, ok, detail=""):
        print(("  PASS " if ok else "  FAIL ") + name + ("" if ok else f" — {detail}"))
        if not ok:
            fails.append(name)

    with sync_playwright() as pw:
        chrome = os.environ.get("PLAYWRIGHT_CHROME", shutil.which("google-chrome") or "")
        b = pw.chromium.launch(**({"executable_path": chrome} if chrome else {}), args=["--no-proxy-server", "--no-sandbox"])
        ctx = b.new_context(viewport={"width": 390, "height": 844}, device_scale_factor=3, is_mobile=True, has_touch=True)
        page = ctx.new_page()
        page.on("console", lambda m: m.type == "error" and errors.append(m.text))
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.goto(url)
        f = page.frame_locator("#frame")
        expect(f.get_by_role("heading", name="Your Plans")).to_be_visible(timeout=15000)
        check("preview shows the dashboard with demo data", f.get_by_text("Learn Rust").first.is_visible())
        page.wait_for_timeout(400)
        page.screenshot(path=str(SHOTS / "17-preview-phone.png"), full_page=True)

        f.get_by_role("navigation", name="Views").get_by_role("button", name="Board", exact=True).tap()
        expect(f.get_by_role("navigation", name="Columns")).to_be_visible()
        # Bring the ticket near the top of the screen first, as a person would scroll.
        # (Playwright cannot scroll a pop-up menu inside an iframe into view.)
        move = f.get_by_role("button", name="Move LR-7")
        box = move.bounding_box()
        page.evaluate(f"window.scrollBy(0, {box['y'] - 90})")
        page.wait_for_timeout(200)
        move.tap()
        f.get_by_role("menuitem", name="Done").tap()
        page.wait_for_timeout(500)
        f.get_by_role("navigation", name="Columns").get_by_role("button", name="Done").tap()
        expect(f.get_by_role("region", name="Done column", exact=False).get_by_text("Defining traits")).to_be_visible()
        check("ticket moves on the board in the preview", True)

        page.reload()
        f = page.frame_locator("#frame")
        f.get_by_role("navigation", name="Views").get_by_role("button", name="Board", exact=True).tap()
        expect(f.get_by_role("region", name="Done column", exact=False).get_by_text("Defining traits")).to_be_visible(timeout=10000)
        check("changes are kept after a reload", True)

        f.get_by_role("navigation", name="Views").get_by_role("button", name="Plan", exact=True).tap()
        f.locator("li", has_text="Getting Started").get_by_role("button", name="Study With Assistant").first.tap()
        expect(page.locator("#toast")).to_contain_text("Getting Started")
        check("'Study With Assistant' shows the chat message", True)
        page.screenshot(path=str(SHOTS / "18-preview-phone-plan.png"))

        page.get_by_role("button", name="Reset Demo").tap()
        page.wait_for_load_state()
        f = page.frame_locator("#frame")
        f.get_by_role("navigation", name="Views").get_by_role("button", name="Board", exact=True).tap()
        expect(f.get_by_role("region", name="Backlog column", exact=False).get_by_text("Defining traits")).to_be_visible(timeout=10000)
        check("Reset Demo restores the demo data", True)

        f.get_by_role("navigation", name="Views").get_by_role("button", name="Library", exact=True).tap()
        f.get_by_role("button", name="Open App").first.tap()
        inner = f.frame_locator("iframe").first
        expect(inner.locator("body")).to_be_visible(timeout=10000)
        check("micro app opens in the preview", True)
        b.close()

    httpd.shutdown()
    # The test browser has no internet, so the Google Fonts request fails; ignore only that.
    real = [e for e in errors if "favicon" not in e and "ERR_NAME_NOT_RESOLVED" not in e]
    check("no script errors", not real, "; ".join(real[:5]))
    print(f"\n{'FAILED' if fails else 'OK'}: {len(fails)} failed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
