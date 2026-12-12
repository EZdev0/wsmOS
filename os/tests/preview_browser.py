#!/usr/bin/env python3
"""Browser test for the published preview host.

Serves docs/ on localhost, loads docs/preview/index.html in Chromium through
Playwright, and drives the page the way a user does: a keyboard shortcut before
the first click, a desktop icon, terminal typing, a wallpaper click, a reload,
and a touch tap plus title drag at phone width. It also checks that every
request stays on the test origin.

This test covers the JavaScript host-to-core path that the Wasmtime suite
cannot reach. It is a separate target because it needs a browser:

    make preview
    python3 -m pip install -r tools/requirements-browser.txt
    python3 -m playwright install chromium
    make preview-browser

Add --screenshots docs/images to regenerate the three committed screenshots.
"""

from __future__ import annotations

import argparse
import json
import threading
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[2]

try:
    from playwright.sync_api import sync_playwright
except ImportError:  # pragma: no cover - exercised on a host without Playwright
    print(
        "Preview browser test needs Playwright: "
        "python3 -m pip install -r tools/requirements-browser.txt "
        "&& python3 -m playwright install chromium",
        file=sys.stderr,
    )
    raise SystemExit(2)


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, format: str, *args: object) -> None:
        pass


def serve_docs() -> tuple[ThreadingHTTPServer, str]:
    handler = partial(QuietHandler, directory=str(ROOT / "docs"))
    server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, f"http://127.0.0.1:{server.server_port}/preview/"


def status(page) -> dict:
    return json.loads(page.evaluate("window.__wsmo.status()"))


def ready(page) -> None:
    page.wait_for_function("window.__wsmo && window.__wsmo.ready()", timeout=20000)
    # The boot screen accepts Enter only after the Rust core reports readiness.
    page.wait_for_function(
        "window.__wsmo.status().includes('\"ready\":true')", timeout=20000
    )
    page.wait_for_timeout(120)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--screenshots",
        type=Path,
        help="write preview-desktop.png, preview-window-drag.png, and preview-phone.png here",
    )
    args = parser.parse_args()

    server, base = serve_docs()
    origin = base.split("/preview/", 1)[0]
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
            context = browser.new_context(viewport={"width": 1400, "height": 900})
            page = context.new_page()
            page_errors: list[str] = []
            requests: list[str] = []
            page.on("pageerror", lambda error: page_errors.append(str(error)))
            page.on(
                "console",
                lambda message: page_errors.append(message.text)
                if message.type == "error"
                else None,
            )
            page.on("request", lambda request: requests.append(request.url))
            page.goto(base, wait_until="load")
            ready(page)
            check("the page reports ready after desktop_init", page.evaluate("window.__wsmo.ready()"))
            current = status(page)
            check("the boot screen is shown first", current["phase"] == "boot", current.get("phase"))
            check("the Rust core reports boot readiness", current["ready"], current.get("ready"))
            page.keyboard.press("Enter")
            page.wait_for_timeout(600)
            current = status(page)
            check("Enter opens the desktop", current["phase"] == "desktop", current.get("phase"))
            check("the desktop starts with seven icons", len(current["icons"]) == 7, current["icons"])
            check("no window is open at start", current["focus"] == -1, current["focus"])
            initial_editor = current["editorBytes"]

            # The shortcut must work before the first pointer click.
            page.keyboard.press("Control+k")
            page.wait_for_timeout(200)
            current = status(page)
            check("Ctrl+K opens the launcher before the first click", current["launcher"], current["launcher"])
            page.keyboard.press("Escape")
            page.wait_for_timeout(150)

            terminal = next(icon for icon in current["icons"] if icon["app"] == "Terminal")
            page.mouse.click(
                terminal["x"] + terminal["w"] / 2,
                terminal["y"] + terminal["h"] / 2,
            )
            page.wait_for_timeout(250)
            current = status(page)
            check("a desktop icon opens the Terminal", current["focusedApp"] == "Terminal", current["focusedApp"])

            page.keyboard.type("calc (2+3)*4")
            page.keyboard.press("Enter")
            page.wait_for_timeout(250)
            current = status(page)
            check("the Rust shell answers calc", current["terminalTail"] == "20", current["terminalTail"])
            page.keyboard.type("theme cyan")
            page.keyboard.press("Enter")
            page.wait_for_timeout(250)
            current = status(page)
            check("the Rust shell changes the theme", current["theme"] == "cyan", current["theme"])

            page.mouse.click(100, 800)
            page.wait_for_timeout(200)
            page.keyboard.type("zz")
            page.wait_for_timeout(150)
            current = status(page)
            check("a wallpaper click drops focus", current["focus"] == -1, current["focus"])
            check("typing without focus does not reach the shell", current["input"] == "", current["input"])

            editor = next(icon for icon in current["icons"] if icon["app"] == "Editor")
            page.mouse.click(editor["x"] + editor["w"] / 2, editor["y"] + editor["h"] / 2)
            page.wait_for_timeout(250)
            page.keyboard.type(" browser note")
            page.wait_for_timeout(700)
            current = status(page)
            saved_editor = current["editorBytes"]
            check(
                "typing into Editor changes the file",
                saved_editor > initial_editor,
                [initial_editor, saved_editor],
            )

            page.reload(wait_until="load")
            ready(page)
            page.keyboard.press("Enter")
            page.wait_for_timeout(600)
            current = status(page)
            check("a reload keeps the chosen theme", current["theme"] == "cyan", current["theme"])
            check("a reload keeps the editor file", current["editorBytes"] == saved_editor, current["editorBytes"])
            check(
                "a reload makes no third-party request",
                all(url.startswith(origin + "/") for url in requests),
                requests,
            )
            check("the page has no browser errors", not page_errors, page_errors)

            # Touch input at phone width: a tap opens the app, a title drag moves it.
            phone = browser.new_context(
                viewport={"width": 400, "height": 640},
                has_touch=True,
                is_mobile=True,
            )
            mobile = phone.new_page()
            mobile.goto(base + "?touch=1", wait_until="load")
            ready(mobile)
            # A phone has no Enter key: tapping the boot screen must enter.
            mobile.touchscreen.tap(200, 400)
            mobile.wait_for_timeout(600)
            check(
                "a boot tap opens the desktop",
                status(mobile)["phase"] == "desktop",
                status(mobile)["phase"],
            )
            current = status(mobile)
            terminal = next(icon for icon in current["icons"] if icon["app"] == "Terminal")
            mobile.touchscreen.tap(
                terminal["x"] + terminal["w"] / 2,
                terminal["y"] + terminal["h"] / 2,
            )
            mobile.wait_for_timeout(250)
            current = status(mobile)
            check("a touch tap opens a window", current["focusedApp"] == "Terminal", current["focusedApp"])
            before = current["windows"][0]
            client = phone.new_cdp_session(mobile)
            x0 = before["x"] + 100
            y0 = before["y"] + 15
            client.send(
                "Input.dispatchTouchEvent",
                {"type": "touchStart", "touchPoints": [{"x": x0, "y": y0}]},
            )
            client.send(
                "Input.dispatchTouchEvent",
                {"type": "touchMove", "touchPoints": [{"x": x0 + 16, "y": y0 + 16}]},
            )
            client.send(
                "Input.dispatchTouchEvent",
                {"type": "touchMove", "touchPoints": [{"x": x0 + 32, "y": y0 + 32}]},
            )
            client.send("Input.dispatchTouchEvent", {"type": "touchEnd", "touchPoints": []})
            mobile.wait_for_timeout(300)
            after = status(mobile)["windows"][0]
            moved = before["x"] != after["x"] or before["y"] != after["y"]
            inside = (
                after["x"] >= 0
                and after["y"] >= 0
                and after["x"] + after["w"] <= 400
                and after["y"] + after["h"] <= 640
            )
            check("a touch title drag moves the window", moved, [before, after])
            check("the touched window stays inside 400 px", inside, after)
            phone.close()

            if args.screenshots:
                args.screenshots.mkdir(parents=True, exist_ok=True)
                shot = browser.new_context(viewport={"width": 1400, "height": 900})
                visual = shot.new_page()
                visual.goto(base + "?shots=1", wait_until="load")
                ready(visual)
                visual.keyboard.press("Enter")
                visual.wait_for_timeout(600)
                visual.mouse.click(
                    terminal["x"] + terminal["w"] / 2,
                    terminal["y"] + terminal["h"] / 2,
                )
                for command in ("ls /", "calc (2+3)*4"):
                    visual.keyboard.type(command)
                    visual.keyboard.press("Enter")
                    visual.wait_for_timeout(150)
                visual.keyboard.type("theme cyan")
                visual.keyboard.press("Enter")
                visual.wait_for_timeout(350)
                visual.screenshot(path=str(args.screenshots / "preview-desktop.png"))
                rect = status(visual)["windows"][0]
                visual.mouse.move(rect["x"] + 80, rect["y"] + 15)
                visual.mouse.down()
                visual.mouse.move(rect["x"] + 180, rect["y"] + 55, steps=6)
                visual.mouse.up()
                visual.wait_for_timeout(250)
                visual.screenshot(path=str(args.screenshots / "preview-window-drag.png"))
                shot.close()

                phone_shot = browser.new_context(
                    viewport={"width": 400, "height": 640},
                    has_touch=True,
                    is_mobile=True,
                )
                visual = phone_shot.new_page()
                visual.goto(base + "?shot=phone", wait_until="load")
                ready(visual)
                visual.keyboard.press("Enter")
                visual.wait_for_timeout(600)
                current = status(visual)
                terminal = next(icon for icon in current["icons"] if icon["app"] == "Terminal")
                visual.touchscreen.tap(
                    terminal["x"] + terminal["w"] / 2,
                    terminal["y"] + terminal["h"] / 2,
                )
                visual.wait_for_timeout(200)
                visual.keyboard.type("theme cyan")
                visual.keyboard.press("Enter")
                visual.wait_for_timeout(300)
                rect = status(visual)["windows"][0]
                visual.touchscreen.tap(rect["x"] + 17, rect["y"] + 21)
                visual.wait_for_timeout(250)
                visual.screenshot(path=str(args.screenshots / "preview-phone.png"))
                phone_shot.close()

            context.close()
            browser.close()
    finally:
        server.shutdown()
        server.server_close()

    if errors:
        print(f"\n{len(errors)} preview browser check(s) failed", file=sys.stderr)
        return 1
    print(f"\n{passed} preview browser checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
