#!/usr/bin/env python3
"""Browser proof for the fetch proxy, real remote pages, and the JS wall.

The test starts the Rust proxy and a local upstream. It then drives the real
preview in Chromium:

  * example.com through the proxy;
  * wikipedia.org through the proxy, with its PNG logo;
  * a local page through the proxy, including CSS url() images;
  * YouTube's blocked page and the Open in your browser action;
  * the local PNG/JPEG page without the proxy.

Run ``make proxy preview`` first. Pass ``--screenshots docs/images/browser``
to write the 1024x768 and 412x915 evidence images.
"""

from __future__ import annotations

import argparse
import json
import socket
import subprocess
import sys
import threading
import time
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PROXY = ROOT / "tools" / "proxy" / "target" / "release" / "wsm-fetch-proxy"

try:
    from playwright.sync_api import sync_playwright
except ImportError:  # pragma: no cover - host without Playwright
    print(
        "Proxy browser proof needs Playwright: "
        "python3 -m pip install -r tools/requirements-browser.txt "
        "&& python3 -m playwright install chromium",
        file=sys.stderr,
    )
    raise SystemExit(2)


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:
        pass


def serve(directory: Path) -> tuple[ThreadingHTTPServer, str]:
    handler = partial(QuietHandler, directory=str(directory))
    server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_port}"


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def wait_port(port: int, timeout: float = 10.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                return
        except OSError:
            time.sleep(0.05)
    raise RuntimeError(f"proxy did not listen on port {port}")


def status(page) -> dict:
    return json.loads(page.evaluate("window.__wsmo.status()"))


def ready(page) -> None:
    page.wait_for_function("window.__wsmo && window.__wsmo.ready()", timeout=20000)
    page.wait_for_function("window.__wsmo.status().includes('\"ready\":true')", timeout=20000)
    page.wait_for_timeout(100)


def open_browser(page) -> None:
    current = status(page)
    width, height = current["size"]
    dock_width = min(width - 24, 520)
    slot = dock_width // 6
    x = (width - dock_width) / 2 + slot + slot / 2
    y = height - 66 - 16 + 33
    page.mouse.click(x, y)
    page.wait_for_timeout(400)


def navigate(page, address: str) -> dict:
    current = status(page)
    window = next(window for window in current["windows"] if window["app"] == "Horizon")
    page.mouse.click(window["x"] + 130, window["y"] + 38 + 22)
    page.wait_for_timeout(60)
    for _ in range(len(status(page)["browser"]["input"])):
        page.keyboard.press("Backspace")
    page.keyboard.type(address)
    page.keyboard.press("Enter")
    # The old idle state is still visible for one tick after Enter. Wait until
    # the address has changed and at least one fetch/render cycle has run.
    page.wait_for_timeout(700)
    return wait_phase(page, "idle")


def wait_phase(page, phase: str, timeout: float = 30.0) -> dict:
    deadline = time.monotonic() + timeout
    current = status(page)
    while current["browser"]["phase"] != phase and time.monotonic() < deadline:
        page.wait_for_timeout(200)
        current = status(page)
    return current


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    if not PROXY.is_file():
        raise SystemExit(f"missing {PROXY}; run make proxy")

    docs_server, base = serve(ROOT / "docs")
    upstream_server, upstream = serve(ROOT / "docs")
    port = free_port()
    log = open("/tmp/wsm-proxy-browser.log", "wb")
    proxy = subprocess.Popen(
        [str(PROXY), "--port", str(port), "--allow-private"],
        stdout=log,
        stderr=log,
    )
    passed = 0
    errors: list[str] = []

    def check(name: str, condition: bool, detail: object = "") -> None:
        nonlocal passed
        if condition:
            passed += 1
            print(f"ok - {name}")
        else:
            errors.append(f"{name}: {detail}")
            print(f"not ok - {name}: {detail}", file=sys.stderr)

    try:
        wait_port(port)
        proxy_url = f"http://127.0.0.1:{port}"
        preview = f"{base}/preview/?proxy={proxy_url}"
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch()

            def fresh(width: int = 1400, height: int = 900):
                context = browser.new_context(viewport={"width": width, "height": height})
                page = context.new_page()
                page.goto(preview, wait_until="load")
                ready(page)
                page.keyboard.press("Enter")
                page.wait_for_timeout(500)
                open_browser(page)
                return context, page

            context, page = fresh()
            current = navigate(page, "https://example.com/")
            check(
                "example.com loads through the proxy",
                current["browser"]["phase"] == "idle" and current["browser"]["error"] == "",
                current["browser"],
            )
            check(
                "the proxied page keeps its real address",
                current["browser"]["url"] == "https://example.com/",
                current["browser"]["url"],
            )
            current = navigate(page, "https://www.wikipedia.org/")
            check("wikipedia.org loads through the proxy", current["browser"]["phase"] == "idle", current["browser"])
            check("the Wikipedia page keeps its PNG logo", current["browser"]["images"] >= 1, current["browser"])
            check("the Wikipedia page exposes real links", len(current["links"]) > 10, len(current["links"]))
            wikipedia = page

            local = f"{upstream}/preview/site/image-test.html"
            current = navigate(page, local)
            check("a local page loads through the proxy", current["browser"]["phase"] == "idle", current["browser"])
            check("the proxied local page applies its stylesheet", current["browser"]["css"] == 1, current["browser"])
            check("the proxied page fetches its PNG and JPEG", current["browser"]["images"] >= 2, current["browser"])
            check("CSS url() images are fetched", current["browser"]["cssImages"] >= 1, current["browser"])

            youtube = navigate(page, "https://www.youtube.com/watch?v=dQw4w9WgXcQ")
            check("YouTube shows the blocked page", youtube["browser"]["phase"] == "blocked", youtube["browser"])
            check("the YouTube reason names JavaScript and video", "JavaScript" in youtube["browser"]["error"] and "video" in youtube["browser"]["error"], youtube["browser"]["error"])
            check(
                "the YouTube page offers both actions",
                any(link["href"] == "file:action/browser/external" for link in youtube["links"])
                and any(link["href"] == "file:action/browser/retry" for link in youtube["links"]),
                youtube["links"][:4],
            )
            page.evaluate("window.__opened = null; window.open = (url) => { window.__opened = url; return null; };")
            external = next(link for link in youtube["links"] if link["href"] == "file:action/browser/external")
            page.mouse.click(external["x"] + external["w"] / 2, external["y"] + external["h"] / 2)
            page.wait_for_timeout(250)
            opened = page.evaluate("window.__opened")
            check(
                "Open in your browser calls the host bridge",
                opened == "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
                opened,
            )

            current = navigate(page, "site/image-test.html")
            check("the local PNG/JPEG page still loads without a proxy request", current["browser"]["phase"] == "idle", current["browser"])
            check("the local page decodes two image resources", current["browser"]["images"] >= 2, current["browser"])
            check("the local CSS image is fetched", current["browser"]["cssImages"] >= 1, current["browser"])

            if args.screenshots:
                args.screenshots.mkdir(parents=True, exist_ok=True)
                for width, height, suffix in ((1024, 768, "1024x768"), (412, 915, "412x915")):
                    shot_context, shot = fresh(width, height)
                    # Debian's simple, real page shows the proxied stylesheet,
                    # navigation, and logo image at both widths.
                    navigate(shot, "https://www.debian.org/")
                    shot.screenshot(path=str(args.screenshots / f"proxied-page-{suffix}.png"))
                    navigate(shot, "https://www.youtube.com/watch?v=dQw4w9WgXcQ")
                    shot.screenshot(path=str(args.screenshots / f"youtube-blocked-{suffix}.png"))
                    navigate(shot, "site/image-test.html")
                    shot.screenshot(path=str(args.screenshots / f"png-image-page-{suffix}.png"))
                    shot_context.close()

                    proxy_context = browser.new_context(viewport={"width": width, "height": height})
                    proxy_page = proxy_context.new_page()
                    proxy_page.goto(proxy_url + "/", wait_until="load")
                    proxy_page.screenshot(path=str(args.screenshots / f"proxy-running-{suffix}.png"))
                    proxy_context.close()

            wikipedia.close()
            context.close()
            browser.close()
    finally:
        proxy.terminate()
        try:
            proxy.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proxy.kill()
        log.close()
        docs_server.shutdown()
        docs_server.server_close()
        upstream_server.shutdown()
        upstream_server.server_close()

    if errors:
        print(f"\n{len(errors)} proxy browser check(s) failed", file=sys.stderr)
        return 1
    print(f"\n{passed} proxy browser checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
