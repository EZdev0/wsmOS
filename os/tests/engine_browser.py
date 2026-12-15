#!/usr/bin/env python3
"""Engine gate for the Taffy layout and the Boa page sandbox.

Serves docs/ on localhost, drives the published preview host in Chromium, and
loads fixture pages through the real OS browser. The checks read the rendered
DOM (`window.__wsmo.browserHtml()`) and the painted canvas pixels, so a
fixture passes only when both the document and the layout are real:

    make preview proxy
    python3 -m pip install -r tools/requirements-browser.txt
    python3 -m playwright install chromium
    make engine-browser

`--screenshots docs/images/engine` writes the committed 1024x768 and 412x915
evidence. The real Wikipedia article needs the fetch proxy, so the gate starts
the release proxy on a free local port, the same way the page loads it.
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

try:
    from playwright.sync_api import sync_playwright
except ImportError:  # pragma: no cover - host without Playwright
    print(
        "Engine browser test needs Playwright: "
        "python3 -m pip install -r tools/requirements-browser.txt "
        "&& python3 -m playwright install chromium",
        file=sys.stderr,
    )
    raise SystemExit(2)

FIXTURES = "fixtures"
WIKIPEDIA = "https://de.wikipedia.org/wiki/Rust_(Programmiersprache)"


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:
        pass


def serve_docs() -> tuple[ThreadingHTTPServer, str]:
    handler = partial(QuietHandler, directory=str(ROOT / "docs"))
    server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_port}/preview/"


def start_proxy() -> subprocess.Popen | None:
    binary = ROOT / "tools/proxy/target/release/wsm-fetch-proxy"
    if not binary.exists():
        print("warning: fetch proxy missing; the real-page capture will fail", file=sys.stderr)
        return None
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    process = subprocess.Popen(
        [str(binary), "--port", str(port)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    deadline = time.monotonic() + 5.0
    while time.monotonic() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                return process
        except OSError:
            time.sleep(0.1)
    process.terminate()
    raise RuntimeError("fetch proxy did not start")


def preview_url(base: str, process: subprocess.Popen | None) -> str:
    if process is None:
        return base
    port = process.args[2]
    return f"{base}?proxy=http://127.0.0.1:{port}"


def status(page) -> dict:
    return json.loads(page.evaluate("window.__wsmo.status()"))


def ready(page) -> None:
    page.wait_for_function("window.__wsmo && window.__wsmo.ready()", timeout=20000)
    page.wait_for_function(
        "window.__wsmo.status().includes('\"ready\":true')", timeout=20000
    )
    page.wait_for_timeout(120)


def dock_point(current: dict, app: str) -> tuple[float, float]:
    width, height = current["size"]
    dock = ["Overview", "Browser", "Terminal", "Files", "Monitor", "RenderLab"]
    dock_width = min(width - 24, 520)
    slot = dock_width // len(dock)
    index = dock.index(app)
    return (
        (width - dock_width) / 2 + index * slot + slot / 2,
        height - 66 - 16 + 33,
    )


def open_browser(page) -> dict:
    current = status(page)
    page.mouse.click(*dock_point(current, "Browser"))
    page.wait_for_timeout(350)
    current = status(page)
    window = next(item for item in current["windows"] if item["app"] == "Horizon")
    page.mouse.click(window["x"] + 130, window["y"] + 38 + 22)
    page.wait_for_timeout(60)
    return current


def browser_window(current: dict) -> dict:
    return next(window for window in current["windows"] if window["app"] == "Horizon")


def content_rect(current: dict) -> tuple[int, int, int, int]:
    window = browser_window(current)
    return (
        window["x"] + 1,
        window["y"] + 38 + 44,
        window["w"] - 2,
        window["h"] - 38 - 44,
    )


def set_address(page, text: str) -> None:
    current = status(page)
    window = browser_window(current)
    page.mouse.click(window["x"] + 130, window["y"] + 38 + 22)
    page.wait_for_timeout(60)
    if not status(page)["browser"]["editing"]:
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
    page.keyboard.type(text)
    page.keyboard.press("Enter")


def wait_for(page, needle: str, phase: str = "idle", timeout: float = 25.0) -> dict:
    page.wait_for_function(
        """([needle, phase]) => {
          const value = JSON.parse(window.__wsmo.status());
          return value.browser.url.includes(needle) && value.browser.phase === phase;
        }""",
        arg=[needle, phase],
        timeout=int(timeout * 1000),
    )
    page.wait_for_timeout(220)
    return status(page)


def load(page, base: str, fixture: str) -> dict:
    set_address(page, base + FIXTURES + "/" + fixture)
    return wait_for(page, fixture)


def html(page) -> str:
    return page.evaluate("window.__wsmo.browserHtml()")


def tone(rgba: list[int], rgb: tuple[int, int, int], tolerance: int = 10) -> bool:
    return all(abs(rgba[i] - rgb[i]) <= tolerance for i in range(3))


def runs_on_row(
    page, x: int, y: int, width: int, rgb: tuple[int, int, int], tolerance: int = 10
) -> list[tuple[int, int]]:
    """Return [start, length] runs of a colour on one painted canvas row."""
    flat = page.evaluate(
        "([x, y, w]) => Array.from(document.querySelector('canvas').getContext('2d')"
        ".getImageData(x, y, w, 1).data)",
        [x, y, width],
    )
    out: list[tuple[int, int]] = []
    start = None
    for index in range(width):
        hit = all(
            abs(flat[index * 4 + channel] - rgb[channel]) <= tolerance
            for channel in range(3)
        )
        if hit and start is None:
            start = index
        elif not hit and start is not None:
            out.append((start, index - start))
            start = None
    if start is not None:
        out.append((start, width - start))
    return [run for run in out if run[1] >= 3]


def best_row(page, rect: tuple[int, int, int, int], rgb, want: int) -> list[tuple[int, int]]:
    """Find the row with the most colour runs inside the document area."""
    x, y, width, height = rect
    best: list[tuple[int, int]] = []
    for offset in range(0, min(height, 620), 3):
        runs = runs_on_row(page, x, y + offset, width, rgb)
        if len(runs) > len(best):
            best = runs
        if len(best) >= want:
            break
    return best


def count_tone(page, rect: tuple[int, int, int, int], rgb, step: int = 4) -> int:
    x, y, width, height = rect
    rows = max(1, height // step)
    total = 0
    for index in range(rows):
        flat = page.evaluate(
            "([x, y, w]) => Array.from(document.querySelector('canvas').getContext('2d')"
            ".getImageData(x, y, w, 1).data)",
            [x, y + index * step, width],
        )
        for pixel in range(width):
            if all(
                abs(flat[pixel * 4 + channel] - rgb[channel]) <= 10
                for channel in range(3)
            ):
                total += 1
    return total


def save_shot(page, directory: Path, name: str) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    page.screenshot(path=str(directory / f"{name}.png"))


def run_checks(page, base: str, check) -> None:
    open_browser(page)

    load(page, base, "js-list.html")
    built = html(page)
    check("the JS list builds five items", built.count("<li") == 5, built[:300])
    check("the JS list has its last item", "Epsilon" in built, built[:300])
    check("the JS list applies a class", 'class="done"' in built, built[:300])

    load(page, base, "click.html")
    before = html(page)
    check("the click page starts at zero", "Clicks: 0" in before, before[:300])
    current = status(page)
    link = next(item for item in current["links"] if item["href"].endswith("#"))
    page.mouse.click(link["x"] + link["w"] / 2, link["y"] + link["h"] / 2)
    page.wait_for_timeout(350)
    after = html(page)
    check("a real click runs the page listener", "Clicked 1" in after, after[:300])
    check("the listener changes the class", "button hit" in after, after[:300])

    load(page, base, "timer.html")
    page.wait_for_timeout(350)
    timers = html(page)
    check("the timer fires", "timer fired" in timers, timers[:300])
    check("clearTimeout cancels its timer", "cancelled timer ran" not in timers, timers[:300])

    load(page, base, "mutate.html")
    page.wait_for_timeout(400)
    mutated = html(page)
    check("a timer mutates the DOM after load", "Timer added this paragraph" in mutated, mutated[:300])
    current = status(page)
    link = next(item for item in current["links"] if item["href"].endswith("#"))
    page.mouse.click(link["x"] + link["w"] / 2, link["y"] + link["h"] / 2)
    page.wait_for_timeout(350)
    mutated = html(page)
    check("a click appends a new node", "Entry 1 added after load" in mutated, mutated[:300])

    load(page, base, "throws.html")
    thrown = html(page)
    logs = status(page)["browserLog"]
    check("a throwing script keeps the page", "after the throwing script" in thrown, thrown[:300])
    check("the throwing script reaches the Monitor log", any("fixture error" in line for line in logs), logs)

    started = __import__("time").monotonic()
    load(page, base, "runaway.html", )
    elapsed = __import__("time").monotonic() - started
    looped = html(page)
    logs = status(page)["browserLog"]
    check("the runaway loop ends under five seconds", elapsed < 5.0, f"{elapsed:.2f}s")
    check("the loop budget is reported", any("budget" in line.lower() for line in logs), logs)
    check("the page survives its runaway script", "after the loop" in looped, looped[:300])
    current = status(page)
    page.mouse.click(*dock_point(current, "Monitor"))
    page.wait_for_timeout(300)
    check("the desktop still responds after the loop", status(page)["focusedApp"] == "Monitor", status(page)["focusedApp"])
    open_browser(page)
    set_address(page, base + FIXTURES + "/runaway.html")
    wait_for(page, "runaway.html")

    load(page, base, "flex.html")
    current = status(page)
    rect = content_rect(current)
    cards = best_row(page, rect, (232, 239, 230), 3)
    check("the flex row paints three cards", len(cards) >= 3, cards)
    if len(cards) >= 3:
        widths = sorted(run[1] for run in cards[:3])
        check("the flex grow factor widens the middle card", widths[-1] > widths[0] * 1.3, cards)
        check("the flex row spans the content width", sum(run[1] for run in cards) > rect[2] * 0.6, (cards, rect))

    load(page, base, "grid.html")
    current = status(page)
    rect = content_rect(current)
    cells = best_row(page, rect, (232, 239, 230), 3)
    check("the grid paints three cells in a row", len(cells) >= 3, cells)
    wide = best_row(page, rect, (216, 231, 210), 1)
    full = best_row(page, rect, (35, 65, 47), 1)
    check("a grid cell spans two columns", bool(wide) and len(cells) >= 1 and wide[0][1] > cells[0][1] * 1.5, (wide, cells))
    check("a grid cell spans the full row", bool(full) and len(cells) >= 1 and full[0][1] > cells[0][1] * 2.4, (full, cells))

    load(page, base, "table.html")
    current = status(page)
    rect = content_rect(current)
    header = best_row(page, rect, (35, 65, 47), 1)
    check("the table header paints across the table", bool(header) and sum(run[1] for run in header) > rect[2] * 0.55, header)
    white = best_row(page, rect, (255, 255, 255), 1)
    check("table body cells stay white", bool(white), white)

    load(page, base, "article.html")
    current = status(page)
    rect = content_rect(current)
    article = html(page)
    check("the article keeps its heading and last line", "Tides, wind, and the long reading" in article and "The end of the fixture is here" in article, article[:200])
    ink = count_tone(page, (rect[0], rect[1], rect[2], min(rect[3], 500)), (29, 42, 34), 4)
    check("the article paints readable text", ink > 1500, ink)
    page.mouse.move(rect[0] + rect[2] / 2, rect[1] + rect[3] / 2)
    for _ in range(5):
        page.mouse.wheel(0, 600)
        page.wait_for_timeout(60)
    page.wait_for_timeout(200)
    check("the long article scrolls", status(page)["scroll"] > 100, status(page)["scroll"])
    for _ in range(8):
        page.mouse.wheel(0, -600)
        page.wait_for_timeout(40)
    page.wait_for_timeout(200)

    load(page, base, "links-300.html")
    links = status(page)["links"]
    check("300 links reach the layout", len(links) == 300, len(links))
    if links:
        current = status(page)
        rect = content_rect(current)
        first = links[0]
        check("the first link sits inside the document", rect[0] <= first["x"] <= rect[0] + rect[2], first)
        page.mouse.click(first["x"] + first["w"] / 2, first["y"] + first["h"] / 2)
        wait_for(page, "table.html")
        check("a link on the 300-link page navigates", status(page)["browser"]["url"].endswith("table.html"), status(page)["browser"]["url"])

    load(page, base, "nodes-4000.html", )
    nodes = html(page)
    check("the 4000-node page keeps all rows", nodes.count('class="row"') == 4000, nodes.count('class="row"'))
    stats = page.evaluate("window.__wsmo.stats()")
    check("the 4000-node page stays inside the wasm heap", stats["peakWasmBytes"] < 512 * 1024 * 1024, stats["peakWasmBytes"])
    page.mouse.move(600, 400)
    for _ in range(8):
        page.mouse.wheel(0, 600)
        page.wait_for_timeout(50)
    page.wait_for_timeout(200)
    check("the 4000-node page scrolls", status(page)["scroll"] > 300, status(page)["scroll"])


def run_screenshots(page, base: str, preview: str, directory: Path, suffix: str) -> None:
    # Start from a fresh desktop. The long fixture run above leaves its own
    # window and scroll state, which must not decide whether a capture loads.
    # Keep the proxy query: the Wikipedia capture needs it.
    page.goto(preview, wait_until="load")
    ready(page)
    page.keyboard.press("Enter")
    page.wait_for_timeout(600)
    open_browser(page)
    # Capture the page across the full screen, not in the small default window.
    page.keyboard.press("Control+Space")
    page.wait_for_timeout(350)
    for fixture, name in (
        ("js-list.html", "js-list"),
        ("click.html", "click-reaction"),
        ("flex.html", "flex"),
        ("grid.html", "grid"),
    ):
        load(page, base, fixture)
        if fixture == "click.html":
            current = status(page)
            link = next(item for item in current["links"] if item["href"].endswith("#"))
            page.mouse.click(link["x"] + link["w"] / 2, link["y"] + link["h"] / 2)
            page.wait_for_timeout(300)
        save_shot(page, directory, f"{name}-{suffix}")
    # The real Wikipedia article. The proxy delivers its large HTML, CSS, and
    # images because de.wikipedia.org sends no CORS header. Its collapsed
    # language list is still in the document, so scroll to the article body;
    # the capture must prove text layout, not the navigation menu.
    set_address(page, WIKIPEDIA)
    wait_for(page, "wikipedia.org", timeout=40.0)
    page.wait_for_timeout(1200)
    width, height = status(page)["size"]
    page.mouse.move(width / 2, height / 2)
    for _ in range(11):
        for _ in range(12):
            page.mouse.wheel(0, 600)
            page.wait_for_timeout(20)
        page.wait_for_timeout(80)
    page.wait_for_timeout(300)
    save_shot(page, directory, f"wikipedia-rust-{suffix}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--screenshots", type=Path, help="write engine screenshots here")
    parser.add_argument("--similarity", action="store_true", help="report the Chromium pixel share")
    args = parser.parse_args()

    server, base = serve_docs()
    proxy = start_proxy()
    preview = preview_url(base, proxy)
    errors: list[str] = []
    passed = 0

    def check(name: str, condition: bool, detail: object = "") -> None:
        nonlocal passed
        if condition:
            passed += 1
            print(f"ok - {name}")
        else:
            errors.append(f"{name}: {detail}")
            print(f"not ok - {name}: {detail}", file=sys.stderr)

    try:
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch()
            for width, height in ((1024, 768), (412, 915)):
                suffix = f"{width}x{height}"
                context = browser.new_context(viewport={"width": width, "height": height})
                page = context.new_page()
                page.goto(preview, wait_until="load")
                ready(page)
                page.keyboard.press("Enter")
                page.wait_for_timeout(600)
                if width == 1024:
                    run_checks(page, base, check)
                else:
                    # Fit checks only; the function above already proved the
                    # engine at desktop size, this pass proves the viewport.
                    open_browser(page)
                    load(page, base, "js-list.html")
                    check("the JS list builds at phone width", "Epsilon" in html(page), html(page)[:200])
                    load(page, base, "flex.html")
                    check("the flex fixture loads at phone width", "Flex row" in html(page), html(page)[:200])
                if args.screenshots:
                    run_screenshots(page, base, preview, args.screenshots, suffix)
                context.close()
            browser.close()
    finally:
        server.shutdown()
        if proxy is not None:
            proxy.terminate()

    check("every engine check passed", not errors, f"{len(errors)} failed")
    print(f"\n{passed} engine checks passed")
    return 0 if not errors else 1


if __name__ == "__main__":
    raise SystemExit(main())
