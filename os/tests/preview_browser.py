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
import base64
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
    try:
        page.wait_for_function("window.__wsmo && window.__wsmo.ready()", timeout=20000)
    except Exception:
        try:
            info = page.evaluate(
                "() => ({has: !!window.__wsmo, boot: document.body.innerText.slice(0, 300), "
                "resources: performance.getEntriesByType('resource').map((r) => r.name).slice(-6)})"
            )
        except Exception as exc:  # pragma: no cover - diagnostic path
            info = str(exc)
        print(f"BOOT FAILURE: {info}", file=sys.stderr)
        raise
    # The boot screen accepts Enter only after the Rust core reports readiness.
    page.wait_for_function(
        "window.__wsmo.status().includes('\"ready\":true')", timeout=20000
    )
    page.wait_for_timeout(120)


DOCK = ["Overview", "Browser", "Terminal", "Files", "Monitor", "RenderLab"]


def dock_point(current: dict, app: str) -> tuple[float, float]:
    width, height = current["size"]
    dock_width = min(width - 24, 520)
    slot = dock_width // len(DOCK)
    index = DOCK.index(app)
    return (
        (width - dock_width) / 2 + index * slot + slot / 2,
        height - 66 - 16 + 33,
    )


def open_browser(page) -> dict:
    current = status(page)
    page.mouse.click(*dock_point(current, "Browser"))
    page.wait_for_timeout(420)
    return status(page)


def browser_window(current: dict) -> dict:
    return next(window for window in current["windows"] if window["app"] == "Horizon")


def focus_address(page) -> None:
    current = status(page)
    rect = browser_window(current)
    page.mouse.click(rect["x"] + 130, rect["y"] + 38 + 22)
    page.wait_for_timeout(120)


def type_address(page, text: str) -> None:
    current = status(page)
    focus_address(page)
    for _ in range(len(current["browser"]["url"])):
        page.keyboard.press("Backspace")
    page.keyboard.type(text)
    page.keyboard.press("Enter")


def measure_start(page) -> None:
    # The host records the time each frame spends in the Rust render and the
    # canvas copy. That is the compositor frame cost, not the vsync interval.
    page.evaluate("() => { window.__drawMark = window.__wsmo.drawTimes().length; }")


def measure_stop(page, label: str, check) -> None:
    deltas = page.evaluate(
        "() => window.__wsmo.drawTimes().slice(window.__drawMark)"
    )
    values = sorted(value for value in deltas if value > 0)
    if not values:
        check(f"{label} produced animation frames", False, deltas)
        return
    p95 = values[min(len(values) - 1, int(len(values) * 0.95))]
    check(f"{label} p95 frame time under 16.7 ms", p95 < 16.7, f"p95={p95:.2f}, max={values[-1]:.2f}")


PERF_SCRIPT = """
(async () => {
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
  const canvas = document.querySelector('canvas');
  const rect = canvas.getBoundingClientRect();
  const sx = rect.width / canvas.width, sy = rect.height / canvas.height;
  const send = (type, x, y) => canvas.dispatchEvent(new PointerEvent(type, {
    bubbles: true, pointerId: 1, pointerType: 'mouse', button: 0,
    buttons: type === 'pointerup' ? 0 : 1,
    clientX: rect.left + x * sx, clientY: rect.top + y * sy
  }));
  const key = (name) => window.dispatchEvent(new KeyboardEvent('keydown', { key: name, ctrlKey: true, bubbles: true }));
  const summarize = (values) => {
    if (!values.length) return { frames: 0, p95: null, max: null };
    const sorted = values.slice().sort((a, b) => a - b);
    const p95 = sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * 0.95))];
    return { frames: sorted.length, p95: Number(p95.toFixed(2)), max: Number(sorted[sorted.length - 1].toFixed(2)) };
  };
  const width = canvas.width, height = canvas.height;
  const dockWidth = Math.min(width - 24, 520), dockX = (width - dockWidth) / 2, slot = dockWidth / 6;
  const bx = dockX + slot + slot / 2, by = height - 66 - 16 + 33;
  let mark = window.__wsmo.drawTimes().length;
  for (let i = 0; i < 3; i += 1) {
    send('pointerdown', bx, by); send('pointerup', bx, by);
    await sleep(320);
    key('w'); await sleep(260);
  }
  const open = summarize(window.__wsmo.drawTimes().slice(mark).filter((v) => v > 0));
  send('pointerdown', bx, by); send('pointerup', bx, by);
  await sleep(400);
  let status = JSON.parse(window.__wsmo.status());
  let win = status.windows.find((window) => window.app === 'Horizon');
  mark = window.__wsmo.drawTimes().length;
  send('pointerdown', win.x + 120, win.y + 15);
  for (let step = 1; step <= 20; step += 1) {
    await frame();
    send('pointermove', win.x + 120 + step * 4, win.y + 15 + step * 3);
  }
  send('pointerup', win.x + 200, win.y + 75);
  await sleep(250);
  const drag = summarize(window.__wsmo.drawTimes().slice(mark).filter((v) => v > 0));
  mark = window.__wsmo.drawTimes().length;
  for (let i = 0; i < 3; i += 1) { key('k'); await sleep(300); key('Escape'); await sleep(260); }
  const launcher = summarize(window.__wsmo.drawTimes().slice(mark).filter((v) => v > 0));
  status = JSON.parse(window.__wsmo.status());
  win = status.windows.find((window) => window.app === 'Horizon');
  send('pointerdown', win.x + 120, win.y + 15); send('pointerup', win.x + 120, win.y + 15);
  await sleep(200);
  mark = window.__wsmo.drawTimes().length;
  key('m'); await sleep(400);
  const minimize = summarize(window.__wsmo.drawTimes().slice(mark).filter((v) => v > 0));
  return { open, drag, launcher, minimize };
})()
"""

STRIP_SCRIPT = """
(async (kind) => {
  const canvas = document.querySelector('canvas');
  const width = canvas.width;
  const height = canvas.height;
  const rect = canvas.getBoundingClientRect();
  const shots = [canvas.toDataURL('image/png')];
  const dockWidth = Math.min(width - 24, 520);
  const slot = Math.floor(dockWidth / 6);
  const x = (width - dockWidth) / 2 + slot + Math.floor(slot / 2);
  const y = height - 66 - 16 + 33;
  const clientX = rect.left + x * rect.width / width;
  const clientY = rect.top + y * rect.height / height;
  if (kind === 'window') {
    for (const type of ['pointerdown', 'pointerup']) {
      canvas.dispatchEvent(new PointerEvent(type, {
        bubbles: true, pointerId: 1, pointerType: 'mouse',
        clientX: clientX, clientY: clientY, button: 0, buttons: type === 'pointerdown' ? 1 : 0
      }));
    }
  } else {
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }));
  }
  for (let i = 0; i < 4; i += 1) {
    await new Promise(requestAnimationFrame);
    shots.push(canvas.toDataURL('image/png'));
  }
  const strip = document.createElement('canvas');
  strip.width = width * shots.length;
  strip.height = height;
  const context = strip.getContext('2d');
  for (let i = 0; i < shots.length; i += 1) {
    const image = new Image();
    image.src = shots[i];
    await image.decode();
    context.drawImage(image, i * width, 0);
  }
  return strip.toDataURL('image/png');
})(%s)
"""


def write_strip(page, kind: str, path: Path) -> None:
    data_url = page.evaluate(STRIP_SCRIPT % json.dumps(kind))
    path.write_bytes(base64.b64decode(data_url.split(",", 1)[1]))


def capture_pages(page, screenshots: Path, suffix: str) -> None:
    current = open_browser(page)
    page.screenshot(path=str(screenshots / f"browser-start-{suffix}.png"))
    link = next(entry for entry in current["links"] if entry["href"] == "site/index.html")
    page.mouse.click(link["x"] + 4, link["y"] + 8)
    page.wait_for_timeout(1200)
    page.screenshot(path=str(screenshots / f"site-page-one-{suffix}.png"))
    current = status(page)
    link = next(entry for entry in current["links"] if entry["href"] == "page-two.html")
    page.mouse.click(link["x"] + 4, link["y"] + 8)
    page.wait_for_timeout(1000)
    page.screenshot(path=str(screenshots / f"site-page-two-{suffix}.png"))
    type_address(page, "https://blocked.invalid/")
    page.wait_for_timeout(1800)
    page.screenshot(path=str(screenshots / f"browser-error-{suffix}.png"))
    page.keyboard.press("Control+k")
    page.wait_for_timeout(350)
    page.screenshot(path=str(screenshots / f"launcher-{suffix}.png"))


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

            # ------------------------------------------------------- browser
            current = open_browser(page)
            check("the Browser opens on its start page", current["browser"]["url"] == "aurora://start", current["browser"])
            check("the Browser start page lists the local site", any(link["href"] == "site/index.html" for link in current["links"]), current["links"][:4])
            link = next(entry for entry in current["links"] if entry["href"] == "site/index.html")
            page.mouse.click(link["x"] + 4, link["y"] + 8)
            page.wait_for_timeout(1200)
            current = status(page)
            check("a link loads the local site through the host fetch bridge", current["browser"]["url"] == "site/index.html", current["browser"])
            check("the external stylesheet is applied", current["browser"]["css"] == 1, current["browser"])
            check("the document BMP image is decoded", current["browser"]["images"] == 1, current["browser"])
            link = next(entry for entry in current["links"] if entry["href"] == "page-two.html")
            page.mouse.click(link["x"] + 4, link["y"] + 8)
            page.wait_for_timeout(900)
            current = status(page)
            check("a second site page loads by navigation", current["browser"]["url"] == "site/page-two.html", current["browser"])
            check("the shared stylesheet stays cached across pages", current["browser"]["css"] == 1, current["browser"])
            rect = browser_window(current)
            page.mouse.click(rect["x"] + 23, rect["y"] + 60)
            page.wait_for_timeout(900)
            check("Back returns to the first site page", status(page)["browser"]["url"] == "site/index.html", status(page)["browser"])
            page.mouse.click(rect["x"] + 83, rect["y"] + 60)
            page.wait_for_timeout(900)
            check("Reload keeps the same page", status(page)["browser"]["url"] == "site/index.html", status(page)["browser"])
            type_address(page, "https://blocked.invalid/")
            page.wait_for_timeout(1800)
            current = status(page)
            check("a blocked fetch shows the error phase", current["browser"]["phase"] == "error", current["browser"])
            check("the error page states the reason", bool(current["browser"]["error"]), current["browser"])
            check("the error page offers Retry and Start", any(link["href"] == "file:action/browser/retry" for link in current["links"]) and any(link["href"] == "file:action/browser/start" for link in current["links"]), current["links"][:4])

            # Reduced motion is a real switch, not a paint trick.
            page.keyboard.press("Control+t")
            page.keyboard.type("theme still")
            page.keyboard.press("Enter")
            page.wait_for_timeout(250)
            current = status(page)
            check("reduced motion can be switched on", current["motion"] is False, current["motion"])
            page.keyboard.press("Control+k")
            page.wait_for_timeout(150)
            current = status(page)
            check("the launcher opens instantly with reduced motion", current["launcher"], current["launcher"])
            check("reduced motion reports no animation frames", page.evaluate("window.__wsmo.animating()") == 0, page.evaluate("window.__wsmo.animating()"))
            page.keyboard.press("Escape")
            page.wait_for_timeout(150)
            check("the launcher closes instantly with reduced motion", status(page)["launcher"] is False, status(page)["launcher"])
            page.keyboard.press("Control+t")
            page.keyboard.type("theme motion")
            page.keyboard.press("Enter")
            page.wait_for_timeout(250)
            check("motion can be switched back on", status(page)["motion"], status(page)["motion"])

            # Measured compositor frame cost, in a clean session. The host
            # records the time each frame spends in Rust render plus the canvas
            # copy; three opens give enough samples for a stable p95.
            page.reload(wait_until="load")
            ready(page)
            page.keyboard.press("Enter")
            page.wait_for_timeout(700)
            perf = page.evaluate(PERF_SCRIPT)
            for key, label in (
                ("open", "window open"),
                ("drag", "window drag"),
                ("launcher", "launcher open"),
                ("minimize", "minimise"),
            ):
                sample = perf[key]
                check(f"{label} produced measured frames", sample["frames"] > 0, sample)
                check(
                    f"{label} p95 frame time under 16.7 ms",
                    sample["p95"] is not None and sample["p95"] < 16.7,
                    f"p95={sample['p95']}, max={sample['max']}, frames={sample['frames']}",
                )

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
                for width, height, suffix in (
                    (1024, 768, "1024x768"),
                    (412, 915, "412x915"),
                ):
                    shot = browser.new_context(viewport={"width": width, "height": height})
                    visual = shot.new_page()
                    visual.goto(base + "?shots=" + suffix, wait_until="load")
                    ready(visual)
                    visual.keyboard.press("Enter")
                    visual.wait_for_timeout(600)
                    capture_pages(visual, args.screenshots, suffix)
                    shot.close()

                for kind, name in (
                    ("window", "window-opening-strip-1024x768.png"),
                    ("launcher", "launcher-opening-strip-1024x768.png"),
                ):
                    shot = browser.new_context(viewport={"width": 1024, "height": 768})
                    visual = shot.new_page()
                    visual.goto(base + "?strip=" + kind, wait_until="load")
                    ready(visual)
                    visual.keyboard.press("Enter")
                    visual.wait_for_timeout(600)
                    write_strip(visual, kind, args.screenshots / name)
                    shot.close()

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
