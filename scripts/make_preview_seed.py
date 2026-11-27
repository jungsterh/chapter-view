#!/usr/bin/env python3
"""Make ui/preview/seed.json: demo data written by the real Rust server.

Usage: python3 scripts/make_preview_seed.py [--bin target/debug/chapter-view]
"""
import argparse, shutil, subprocess, sys, tempfile, time, urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tests" / "e2e"))
import ui_e2e  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument("--bin", default=str(ROOT / "target" / "debug" / "chapter-view"))
args = ap.parse_args()
tmp = Path(tempfile.mkdtemp())
port = ui_e2e.free_port()
srv = subprocess.Popen([args.bin, "--http", "--port", str(port), "--data", str(tmp / "data.json")], stderr=subprocess.DEVNULL)
try:
    for _ in range(100):
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=1)
            break
        except Exception:
            time.sleep(0.1)
    ui_e2e.seed(ui_e2e.Mcp(f"http://127.0.0.1:{port}/mcp"))
finally:
    srv.terminate()
    srv.wait()
out = ROOT / "ui" / "preview" / "seed.json"
shutil.copy(tmp / "data.json", out)
print(f"wrote {out.relative_to(ROOT)} ({out.stat().st_size // 1024} KB)")
