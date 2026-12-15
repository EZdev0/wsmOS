#!/usr/bin/env python3
"""Measure how close the Taffy render is to Chromium on the same page.

Both sides render at the same content width and height: the OS screenshot is
cropped to the browser document area, and Chromium uses that exact viewport.
The comparison is a per-pixel RGB tolerance on a half-scale copy of both
images. The script writes the two inputs, the difference image, and a JSON
file with the numbers into docs/images/engine/.

    make preview
    python3 -m pip install -r tools/requirements-browser.txt
    python3 -m playwright install chromium
    python3 os/tests/layout_similarity.py

This is evidence, not a gate: font faces and the supported CSS subset differ,
so the share is a lower bound on visual agreement, not a test threshold.
"""

from __future__ import annotations

import argparse
import base64
import json
import subprocess
import threading
import time
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

try:
    from playwright.sync_api import sync_playwright
except ImportError:  # pragma: no cover
    raise SystemExit(
        "needs Playwright: python3 -m pip install -r tools/requirements-browser.txt"
    )

TOLERANCE = 32
WIKIPEDIA = "https://de.wikipedia.org/wiki/Rust_(Programmiersprache)"
DEBIAN = "https://www.debian.org/"
FLEX = "fixtures/flex.html"


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:
        pass


def serve_docs() -> tuple[ThreadingHTTPServer, str]:
    handler = partial(QuietHandler, directory=str(ROOT / "docs"))
    server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_port}/preview/"


def status(page) -> dict:
    return json.loads(page.evaluate("window.__wsmo.status()"))


def wait_ready(page) -> None:
    page.wait_for_function("window.__wsmo && window.__wsmo.ready()", timeout=20000)
    page.wait_for_function(
        "window.__wsmo.status().includes('\"ready\":true')", timeout=20000
    )
    page.wait_for_timeout(150)


def open_browser(page) -> dict:
    current = status(page)
    width, height = current["size"]
    if not any(window["app"] == "Horizon" for window in current["windows"]):
        dock = min(width - 24, 520)
        page.mouse.click(
            (width - dock) / 2 + dock / 6 + dock / 12,
            height - 66 - 16 + 33,
        )
        page.wait_for_timeout(450)
    current = status(page)
    window = next(item for item in current["windows"] if item["app"] == "Horizon")
    page.mouse.click(window["x"] + 130, window["y"] + 38 + 22)
    page.wait_for_timeout(60)
    # Use the whole 1024x768 screen for the document comparison, not the small
    # default window. The content area is then about 1022 x 686.
    page.keyboard.press("Control+Space")
    page.wait_for_timeout(350)
    return status(page)


def navigate(page, address: str) -> dict:
    current = status(page)
    window = next(item for item in current["windows"] if item["app"] == "Horizon")
    page.mouse.click(window["x"] + 130, window["y"] + 38 + 22)
    page.wait_for_timeout(60)
    count = len(status(page)["browser"]["input"])
    page.evaluate(
        """(count) => {
          for (let i = 0; i < count; i += 1) {
            window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Backspace', bubbles: true }));
          }
        }""",
        count,
    )
    page.keyboard.type(address)
    page.keyboard.press("Enter")
    return status(page)


def content_rect(current: dict) -> tuple[int, int, int, int]:
    window = next(item for item in current["windows"] if item["app"] == "Horizon")
    return (
        window["x"] + 1,
        window["y"] + 38 + 44,
        window["w"] - 2,
        window["h"] - 38 - 44,
    )


def compare(page, first: bytes, second: bytes) -> dict:
    """Compare two PNGs in the browser canvas and return the share and diff."""
    return page.evaluate(
        """async ([a, b, tolerance]) => {
          const load = (data) => new Promise((resolve, reject) => {
            const image = new Image();
            image.onload = () => resolve(image);
            image.onerror = reject;
            image.src = 'data:image/png;base64,' + data;
          });
          const [one, two] = await Promise.all([load(a), load(b)]);
          const width = Math.max(1, Math.round(one.width / 2));
          const height = Math.max(1, Math.round(one.height / 2));
          const make = (image) => {
            const canvas = document.createElement('canvas');
            canvas.width = width; canvas.height = height;
            const context = canvas.getContext('2d');
            context.imageSmoothingEnabled = false;
            context.drawImage(image, 0, 0, width, height);
            return context.getImageData(0, 0, width, height);
          };
          const left = make(one), right = make(two);
          const diff = document.createElement('canvas');
          diff.width = width; diff.height = height;
          const output = diff.getContext('2d');
          const pixels = output.createImageData(width, height);
          let close = 0, sum = 0;
          for (let i = 0; i < width * height; i += 1) {
            let worst = 0, total = 0;
            for (let c = 0; c < 3; c += 1) {
              const delta = Math.abs(left.data[i * 4 + c] - right.data[i * 4 + c]);
              worst = Math.max(worst, delta); total += delta;
            }
            sum += total / 3;
            if (worst <= tolerance) close += 1;
            const shade = Math.max(0, 235 - worst * 2);
            pixels.data[i * 4] = worst > tolerance ? 190 : shade;
            pixels.data[i * 4 + 1] = worst > tolerance ? 70 : shade;
            pixels.data[i * 4 + 2] = worst > tolerance ? 70 : shade;
            pixels.data[i * 4 + 3] = 255;
          }
          output.putImageData(pixels, 0, 0);
          return {
            width, height,
            share: close / (width * height),
            meanError: sum / (width * height),
            diff: diff.toDataURL('image/png').split(',')[1]
          };
        }""",
        [base64.b64encode(first).decode(), base64.b64encode(second).decode(), TOLERANCE],
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "docs/images/engine")
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)

    proxy = ROOT / "tools/proxy/target/release/wsm-fetch-proxy"
    proxy_process = None
    proxy_url = ""
    if proxy.exists():
        proxy_process = subprocess.Popen(
            [str(proxy), "--port", "8799"],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        proxy_url = "?proxy=http://127.0.0.1:8799"
        time.sleep(0.6)

    server, base = serve_docs()
    report: dict[str, dict] = {}
    try:
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch()
            context = browser.new_context(viewport={"width": 1024, "height": 768})
            page = context.new_page()
            page.goto(base + proxy_url, wait_until="load")
            wait_ready(page)
            page.keyboard.press("Enter")
            page.wait_for_timeout(500)
            open_browser(page)

            for name, address, wait in (
                ("wikipedia-rust", WIKIPEDIA, 90.0),
                ("debian", DEBIAN, 60.0),
                ("flex", base + FLEX, 25.0),
            ):
                navigate(page, address)
                deadline = time.monotonic() + wait
                while status(page)["browser"]["phase"] == "loading" and time.monotonic() < deadline:
                    page.wait_for_timeout(500)
                page.wait_for_timeout(800)
                current = status(page)
                x, y, width, height = content_rect(current)
                # The document area is clipped so both sides share a viewport.
                os_shot = page.screenshot(
                    clip={"x": x, "y": y, "width": width, "height": height}
                )
                (args.output / f"os-{name}-1024x768.png").write_bytes(os_shot)

                reference = browser.new_context(viewport={"width": width, "height": height})
                ref_page = reference.new_page()
                ref_page.goto(address, wait_until="load", timeout=45000)
                ref_page.wait_for_timeout(1200)
                ref_shot = ref_page.screenshot()
                (args.output / f"chromium-{name}-1024x768.png").write_bytes(ref_shot)
                reference.close()

                result = compare(page, os_shot, ref_shot)
                (args.output / f"diff-{name}-1024x768.png").write_bytes(
                    base64.b64decode(result["diff"])
                )
                report[name] = {
                    "phase": current["browser"]["phase"],
                    "width": result["width"],
                    "height": result["height"],
                    "tolerance": TOLERANCE,
                    "pixel_share_within_tolerance": round(result["share"], 4),
                    "mean_channel_error": round(result["meanError"], 2),
                }
                print(name, report[name])
            context.close()
            browser.close()
    finally:
        server.shutdown()
        if proxy_process is not None:
            proxy_process.terminate()

    (args.output / "similarity.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
