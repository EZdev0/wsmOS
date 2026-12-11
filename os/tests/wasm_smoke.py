#!/usr/bin/env python3
"""Execute the Rust WASM C ABI with Wasmtime; this test contains no JavaScript."""
from __future__ import annotations

import argparse
import json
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
    if module.imports:
        raise SystemExit(f"unexpected host imports: {[item.module + '.' + item.name for item in module.imports]}")

    store = wasmtime.Store(engine)
    instance = wasmtime.Instance(store, module, [])
    exports = instance.exports(store)
    memory = exports["memory"]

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
    check("renderer hit-tests links", result_text(call("br_hit", browser_id, 100, 5)) == "http://t.local/x")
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

    print(f"\n{passed} Wasmtime smoke checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
