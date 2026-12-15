#!/usr/bin/env python3
"""Execute the Rust WASM C ABI with Wasmtime; this test contains no JavaScript."""
from __future__ import annotations

import argparse
import json
import struct
from pathlib import Path

import wasmtime

ROOT = Path(__file__).resolve().parents[2]
WASM = ROOT / "os" / "target" / "wasm32-unknown-unknown" / "release" / "aurora_wasm.wasm"


def main() -> int:
    parser = argparse.ArgumentParser(description="Execute the aurora-wasm C ABI with Wasmtime.")
    parser.add_argument(
        "--module",
        type=Path,
        default=WASM,
        help="module to test; defaults to the fresh build, pass docs/preview/aurora.wasm for the committed preview",
    )
    args = parser.parse_args()
    wasm_path = args.module if args.module.is_absolute() else (Path.cwd() / args.module)
    if not wasm_path.is_file():
        raise SystemExit(f"missing {wasm_path}; build aurora-wasm first")
    print(f"module: {wasm_path}")

    engine = wasmtime.Engine()
    module = wasmtime.Module.from_file(engine, str(wasm_path))
    imports = [item.module + "." + item.name for item in module.imports]
    if sorted(imports) != ["env.host_fetch", "env.host_open_external"]:
        raise SystemExit(f"unexpected host imports: {imports}")

    requested: list[tuple[int, str]] = []
    opened: list[str] = []
    memory_holder: dict[str, object] = {}

    def host_fetch(request_id: int, pointer: int, length: int) -> None:
        memory = memory_holder["memory"]
        url = bytes(memory.read(store, pointer, pointer + length)).decode("utf-8")
        requested.append((request_id, url))

    def host_open_external(pointer: int, length: int) -> None:
        memory = memory_holder["memory"]
        url = bytes(memory.read(store, pointer, pointer + length)).decode("utf-8")
        opened.append(url)

    store = wasmtime.Store(engine)
    linker = wasmtime.Linker(engine)
    fetch_type = wasmtime.FuncType(
        [wasmtime.ValType.i32(), wasmtime.ValType.i32(), wasmtime.ValType.i32()], []
    )
    linker.define(store, "env", "host_fetch", wasmtime.Func(store, fetch_type, host_fetch))
    open_type = wasmtime.FuncType([wasmtime.ValType.i32(), wasmtime.ValType.i32()], [])
    linker.define(store, "env", "host_open_external", wasmtime.Func(store, open_type, host_open_external))
    instance = linker.instantiate(store, module)
    exports = instance.exports(store)
    memory = exports["memory"]
    memory_holder["memory"] = memory

    def put(data: str | bytes) -> tuple[int, int]:
        encoded = data.encode("utf-8") if isinstance(data, str) else data
        pointer = exports["aur_alloc"](store, len(encoded))
        memory.write(store, encoded, start=pointer)
        return pointer, len(encoded)

    def result_bytes(status: int) -> bytes | None:
        if status < 0:
            return None
        pointer = exports["result_ptr"](store)
        length = exports["result_len"](store)
        return bytes(memory.read(store, pointer, pointer + length))

    def result_text(status: int) -> str | None:
        data = result_bytes(status)
        return None if data is None else data.decode("utf-8", errors="replace")

    def call(name: str, *arguments: str | bytes | int) -> int:
        allocations: list[tuple[int, int]] = []
        flat: list[int] = []
        try:
            for argument in arguments:
                if isinstance(argument, int):
                    flat.append(argument)
                else:
                    pointer, length = put(argument)
                    allocations.append((pointer, length))
                    flat.extend((pointer, length))
            return exports[name](store, *flat)
        finally:
            for pointer, length in allocations:
                exports["aur_free"](store, pointer, length)

    passed = 0

    def check(name: str, condition: bool, detail: str = "") -> None:
        nonlocal passed
        if not condition:
            raise AssertionError(f"FAIL - {name}: {detail}")
        passed += 1
        print(f"ok - {name}")

    check("version", result_text(exports["aur_version"](store)) == "0.1.0")

    check(
        "shell executes Rust commands",
        result_text(call("os_exec", "calc (2+3)*4")) == "20\n",
    )
    process_list = result_text(call("os_exec", "ps")) or ""
    check("shell exposes core tasks", "compositor" in process_list and "browser" in process_list, process_list)
    check("shell can spawn a bounded job", "spawned job" in (result_text(call("os_exec", "spawn job 2 5")) or ""))
    exports["os_tick"](store, 100)
    check("bounded shell job exits", "job" not in (result_text(call("os_exec", "ps")) or ""))

    stats = json.loads(result_text(exports["os_stats_json"](store)) or "null")
    check("stats ABI returns valid live JSON", len(stats["procs"]) >= 5 and stats["ticks"] >= 100)

    check("VFS creates a directory", call("fs_mkdir", "/tmp/x") == 0)
    check("VFS writes a file", call("fs_write", "/tmp/x/a.txt", "hi") == 0)
    check("VFS reads the same bytes", result_text(call("fs_read", "/tmp/x/a.txt")) == "hi")
    listing = json.loads(result_text(call("fs_list", "/tmp/x")) or "null")
    check("VFS lists child metadata", listing == [{"name": "a.txt", "dir": False, "size": 2}])
    snapshot = result_bytes(exports["fs_snapshot"](store))
    check("VFS snapshot is not empty", snapshot is not None and len(snapshot) > 8)
    check("VFS removes a directory", call("fs_remove", "/tmp/x") == 0)
    check("VFS restores a binary snapshot", call("fs_restore", snapshot or b"") == 0)
    check("restored VFS retains file content", result_text(call("fs_read", "/tmp/x/a.txt")) == "hi")

    request = result_text(call("http_request", "https://example.com/a?b=1")) or ""
    check("HTTP request builder emits a safe GET", request.startswith("GET /a?b=1 HTTP/1.1\r\nHost: example.com\r\n"))
    check(
        "URL resolver normalizes relative references",
        result_text(call("url_resolve", "http://a.com/x/y.html", "../z")) == "http://a.com/z",
    )
    raw_response = (
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n"
        "Transfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n"
    )
    check("HTTP parser decodes chunked content", call("http_response", raw_response) == 200)
    check("HTTP body is available through the ABI", result_text(exports["http_body_text"](store)) == "hello")
    check("HTTP headers are case-insensitive", result_text(call("http_header", "Content-Type")) == "text/html")

    browser_id = exports["br_new"](store)
    html = "<body style='margin:0;background:#ff0000'><p style='margin:0;color:#fff'>Hello <a href='/x'>link</a></p></body>"
    check("browser accepts an HTML document", call("br_load_html", browser_id, "http://t.local/", html) == 0)
    page_height = exports["br_layout"](store, browser_id, 300)
    check("browser computes bounded layout geometry", 10 < page_height < 60, str(page_height))
    width, height = 300, 80
    pixels_pointer = exports["br_render"](store, browser_id, width, height, 0)
    pixels = bytes(memory.read(store, pixels_pointer, pixels_pointer + width * height * 4))
    red_pixel = pixels[(height - 1) * width * 4 + 4 : (height - 1) * width * 4 + 8]
    white_pixels = sum(
        1
        for offset in range(0, len(pixels), 4)
        if pixels[offset : offset + 4] == bytes((255, 255, 255, 255))
    )
    check("Rust renderer paints exact framebuffer colors", red_pixel == bytes((255, 0, 0, 255)))
    check("Rust renderer paints glyph pixels", white_pixels > 30, str(white_pixels))
    link_hits = [
        x
        for x in range(0, 200)
        if result_text(call("br_hit", browser_id, x, 5)) == "http://t.local/x"
    ]
    check("renderer hit-tests links", bool(link_hits), str(link_hits[:8]))
    check("renderer rejects non-link hit-tests", call("br_hit", browser_id, 5, 5) == -1)
    exports["br_free"](store, browser_id)

    browser_id = exports["br_new"](store)
    for url in ("about:home", "about:features"):
        pointer, length = put(url)
        try:
            exports["br_visit"](store, browser_id, pointer, length)
        finally:
            exports["aur_free"](store, pointer, length)
    check("browser history navigates backward", result_text(exports["br_back"](store, browser_id)) == "about:home")
    check("browser history navigates forward", result_text(exports["br_forward"](store, browser_id)) == "about:features")
    exports["br_free"](store, browser_id)

    # ------------------------------------------------------------- desktop
    # These calls are the exact host-to-core path that docs/preview/host.js
    # uses: initialize, copy the RGBA framebuffer, click, type, resize.
    def desktop_key(named: str, ch: int = 0, ctrl: int = 0, alt: int = 0, shift: int = 0) -> int:
        pointer, length = put(named)
        try:
            return exports["desktop_key"](store, pointer, length, ch, ctrl, alt, shift)
        finally:
            exports["aur_free"](store, pointer, length)

    exports["desktop_init"](store, 900, 600)
    desktop = json.loads(result_text(exports["desktop_status_json"](store)) or "null")
    check("the boot screen owns the first frame", desktop["phase"] == "boot")
    check("desktop starts without an open window", desktop["focus"] == -1 and desktop["windows"] == [])
    check("desktop starts with seven app icons", len(desktop["icons"]) == 7, str(desktop["icons"]))

    width = exports["desktop_width"](store)
    height = exports["desktop_height"](store)
    for _ in range(20):
        exports["desktop_render"](store)
    desktop_key("Enter")
    for _ in range(20):
        exports["desktop_render"](store)
    desktop = json.loads(result_text(exports["desktop_status_json"](store)) or "null")
    check("Enter leaves the boot screen", desktop["phase"] == "desktop", desktop["phase"])
    check("the animation clock reports an idle desktop", exports["desktop_animating"](store) == 0)

    pixels_pointer = exports["desktop_render"](store)
    pixels = bytes(memory.read(store, pixels_pointer, pixels_pointer + width * height * 4))
    colors = {pixels[offset : offset + 4] for offset in range(0, width * height * 4, 4000)}
    check("desktop compositor paints a full wallpaper frame", len(colors) > 8, str(len(colors)))

    terminal_icon = next(icon for icon in desktop["icons"] if icon["app"] == "Terminal")
    tap_x = terminal_icon["x"] + terminal_icon["w"] // 2
    tap_y = terminal_icon["y"] + 20
    exports["desktop_pointer"](store, 0, tap_x, tap_y)
    exports["desktop_pointer"](store, 2, tap_x, tap_y)
    desktop = json.loads(result_text(exports["desktop_status_json"](store)) or "null")
    check("icon tap opens and focuses a window", desktop["focusedApp"] == "Terminal")

    for character in "calc (2+3)*4":
        desktop_key("", ord(character))
    desktop_key("Enter")
    desktop = json.loads(result_text(exports["desktop_status_json"](store)) or "null")
    check("focused terminal runs the shared shell", desktop["terminalTail"] == "20", desktop["terminalTail"])

    for character in "theme cyan":
        desktop_key("", ord(character))
    desktop_key("Enter")
    check("shell theme command reaches the desktop", "accent=cyan" in (result_text(exports["desktop_theme_state"](store)) or ""))

    clock_pointer, clock_length = put("09:41")
    try:
        exports["desktop_clock"](store, clock_pointer, clock_length)
    finally:
        exports["aur_free"](store, clock_pointer, clock_length)
    exports["desktop_pointer"](store, 0, width - 8, 6)
    desktop = json.loads(result_text(exports["desktop_status_json"](store)) or "null")
    check("wallpaper click drops focus but keeps the window", desktop["focus"] == -1 and len(desktop["windows"]) == 1)

    exports["desktop_resize"](store, 400, 620)
    exports["desktop_pointer"](store, 0, 200, 200)
    desktop = json.loads(result_text(exports["desktop_status_json"](store)) or "null")
    check("desktop keeps windows inside a 400 px screen", all(w["x"] + w["w"] <= 400 for w in desktop["windows"]))
    exports["desktop_resize"](store, 1400, 900)
    exports["desktop_render"](store)
    desktop = json.loads(result_text(exports["desktop_status_json"](store)) or "null")
    check("desktop resizes to 1400 px and keeps its windows", desktop["size"] == [1400, 900] and len(desktop["windows"]) == 1)

    # Host boot order: create the session, then restore the saved VFS.
    exports["desktop_init"](store, 800, 600)
    call("fs_write", "/home/user/notes.txt", "persisted-note")
    saved_files = result_bytes(exports["fs_snapshot"](store))
    exports["desktop_init"](store, 800, 600)
    check("fresh session starts from the seeded note", json.loads(result_text(exports["desktop_status_json"](store)))["editorBytes"] == 104)
    call("fs_restore", saved_files or b"")
    restored = json.loads(result_text(exports["desktop_status_json"](store)))
    check("file restore reaches the editor buffer", restored["editorBytes"] == len("persisted-note"), str(restored["editorBytes"]))

    # ------------------------------------------------------------- browser
    exports["desktop_init"](store, 900, 600)
    requested.clear()
    call("desktop_browser_open", "site/index.html")
    exports["desktop_tick"](store, 100)
    check("the browser asks the host for a local page", requested[-1][1].endswith("site/index.html"), str(requested))
    document_id = requested[-1][0]
    html = (
        "<html><head><link rel='stylesheet' href='style.css'></head><body>"
        "<h1>Field Notes</h1><p>Rendered by the Rust engine.</p>"
        "<img src='img/coast.bmp' width='120' height='60'></body></html>"
    )
    call("aurora_fetch_result", document_id, 1, html)
    exports["desktop_tick"](store, 120)
    resources = requested[1:]
    check("the browser queues the external stylesheet", any(url.endswith("style.css") for _, url in resources), str(resources))
    check("the browser queues the document image", any(url.endswith("coast.bmp") for _, url in resources), str(resources))

    def tiny_bmp() -> bytes:
        header = b"BM" + struct.pack("<IHHI", 54 + 16, 0, 0, 54)
        dib = struct.pack("<IiiHHIIiiII", 40, 2, 2, 1, 24, 0, 16, 2835, 2835, 0, 0)
        row = bytes((0, 0, 255, 0, 255, 0, 0, 0))
        return header + dib + row + row

    for request_id, url in resources:
        if url.endswith("style.css"):
            call("aurora_fetch_result", request_id, 1, "body{background:#f6f7f4} h1{font-size:28px} img{max-width:100%}")
        elif url.endswith("coast.bmp"):
            call("aurora_fetch_result", request_id, 1, tiny_bmp())
    exports["desktop_tick"](store, 140)
    browser = json.loads(result_text(exports["desktop_status_json"](store)))["browser"]
    check("the browser settles after its resources", browser["phase"] == "idle", str(browser))
    check("the external stylesheet reaches the page", browser["css"] == 1, str(browser))
    check("the image decodes into the page", browser["images"] == 1, str(browser))

    call("desktop_browser_open", "https://blocked.invalid/")
    exports["desktop_tick"](store, 160)
    failed_id = requested[-1][0]
    call("aurora_fetch_result", failed_id, 0, "Failed to fetch (CORS, TLS, or offline)")
    failed = json.loads(result_text(exports["desktop_status_json"](store)))["browser"]
    check("a blocked fetch produces an error state", failed["phase"] == "error", str(failed))
    check("the error state carries the reason", "CORS" in failed["error"], str(failed))

    # Start a clean desktop and open the Browser through the launcher.
    exports["desktop_init"](store, 900, 600)
    for _ in range(20):
        exports["desktop_render"](store)
    desktop_key("Enter")
    for _ in range(20):
        exports["desktop_render"](store)
    desktop_key("k", 0, 1)
    for character in "browser":
        desktop_key("", ord(character))
    desktop_key("Enter")
    exports["desktop_render"](store)

    # YouTube is fetched like any page. Its real content renders; the host's
    # "open in real browser" action is a toolbar button, not a page notice.
    call("desktop_browser_open", "https://www.youtube.com/watch?v=dQw4w9WgXcQ")
    exports["desktop_tick"](store, 220)
    youtube = json.loads(result_text(exports["desktop_status_json"](store)))["browser"]
    check("YouTube is fetched instead of blocked", youtube["phase"] in ("loading", "idle") and "blocked" not in str(youtube), str(youtube))
    youtube_id = requested[-1][0]
    youtube_html = (
        "<html><body><h1>Rick Astley - Never Gonna Give You Up</h1>"
        "<p id='views'>loading</p><script>"
        "document.getElementById('views').textContent = '1,600,000,000 views';"
        "</script></body></html>"
    )
    call("aurora_fetch_result", youtube_id, 1, youtube_html)
    exports["desktop_tick"](store, 300)
    youtube = json.loads(result_text(exports["desktop_status_json"](store)))["browser"]
    check("the YouTube page renders its real content", youtube["phase"] == "idle" and youtube["error"] == "", str(youtube))
    check("no page reason mentions JavaScript", "JavaScript" not in youtube["error"], str(youtube))
    html_now = result_text(exports["desktop_browser_html"](store))
    check("the loaded page keeps its fetched content", "Never Gonna Give You Up" in html_now, html_now[:200])
    windows = json.loads(result_text(exports["desktop_status_json"](store)))["windows"]
    horizon = next(window for window in windows if window["app"] == "Horizon")
    ex = horizon["x"] + horizon["w"] - 90 + 15
    ey = horizon["y"] + 38 + 7 + 15
    exports["desktop_pointer"](store, 0, ex, ey)
    exports["desktop_pointer"](store, 2, ex, ey)
    check("the chrome button opens the address in the real browser", opened == ["https://www.youtube.com/watch?v=dQw4w9WgXcQ"], str(opened))

    # The JavaScript sandbox builds a list, reacts to a click, and runs a timer.
    call("desktop_browser_open", "https://app.example.com/")
    exports["desktop_tick"](store, 400)
    app_id = requested[-1][0]
    call("aurora_fetch_result", app_id, 1, (
        "<html><body><ul id='list'></ul><a id='go' href='#'>go</a><p id='t'>waiting</p>"
        "<script>var ul=document.getElementById('list');"
        "for(var i=1;i<=3;i++){var li=document.createElement('li');li.textContent='Row '+i;ul.appendChild(li);}"
        "document.getElementById('go').addEventListener('click',function(){this.textContent='clicked';"
        "document.getElementById('go').classList.add('hit');});"
        "setTimeout(function(){document.getElementById('t').textContent='timer fired';},100);"
        "</script></body></html>"
    ))
    exports["desktop_tick"](store, 500)
    app = json.loads(result_text(exports["desktop_status_json"](store)))["browser"]
    check("the script page settles", app["phase"] == "idle", str(app))
    html_now = result_text(exports["desktop_browser_html"](store))
    check("the script built its list", "Row 3" in html_now, html_now[:300])
    check("the timer fired", "timer fired" in html_now, html_now[:300])
    exports["desktop_render"](store)
    links = json.loads(result_text(exports["desktop_status_json"](store)))["links"]
    go = next(link for link in links if link["href"].endswith("#"))
    print("DEBUG go", go, "scroll", json.loads(result_text(exports["desktop_status_json"](store)))["scroll"])
    exports["desktop_pointer"](store, 0, go["x"] + go["w"] // 2, go["y"] + go["h"] // 2)
    exports["desktop_pointer"](store, 2, go["x"] + go["w"] // 2, go["y"] + go["h"] // 2)
    print("DEBUG log", json.loads(result_text(exports["desktop_status_json"](store)))["browserLog"])
    html_now = result_text(exports["desktop_browser_html"](store))
    check("a real click runs the page listener", "clicked" in html_now and "hit" in html_now, html_now[:300])

    # A runaway loop is stopped by the step budget and keeps the page usable.
    call("desktop_browser_open", "https://loop.example.com/")
    exports["desktop_tick"](store, 600)
    loop_id = requested[-1][0]
    call("aurora_fetch_result", loop_id, 1, (
        "<html><body><h1>loop</h1><script>while (true) {}</script>"
        "<p>after the loop</p></body></html>"
    ))
    exports["desktop_tick"](store, 800)
    loop = json.loads(result_text(exports["desktop_status_json"](store)))["browser"]
    check("the runaway loop does not freeze the page", loop["phase"] == "idle", str(loop))
    logs = json.loads(result_text(exports["desktop_status_json"](store)))["browserLog"]
    check("the sandbox budget is reported in the Monitor log", any("budget" in line.lower() for line in logs), logs)
    html_now = result_text(exports["desktop_browser_html"](store))
    check("the page after a stopped script keeps its content", "after the loop" in html_now, html_now[:200])

    print(f"\n{passed} Wasmtime smoke checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
