#!/usr/bin/env python3
"""Browser proof for the online transport chain and failure pages.

This suite drives the real preview in Chromium. First it plays the public
relays with request stubs: direct fail, proxy.cors.dev, cors.page, AllOrigins
JSON, a slow relay, a dead relay, an oversized body, a gzip body, and the
all-fail error page. It then checks the configured local proxy stays first.
Finally it loads four real pages through the public relays. It needs Playwright
and Chromium and a network connection for the live checks.

Run ``make preview`` first. Pass ``--stubs-only`` to skip the live pages.
"""

from __future__ import annotations

import argparse
import base64
import gzip
import json
import threading
import time
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

ROOT = Path(__file__).resolve().parents[2]

try:
    from playwright.sync_api import sync_playwright
except ImportError:  # pragma: no cover - host without Playwright
    print(
        "Transport browser proof needs Playwright: "
        "python3 -m pip install -r tools/requirements-browser.txt "
        "&& python3 -m playwright install chromium",
        file=__import__("sys").stderr,
    )
    raise SystemExit(2)

PNG_1X1 = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII="
)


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


def navigate(page, address: str, timeout: float = 45.0) -> dict:
    current = status(page)
    window = next(item for item in current["windows"] if item["app"] == "Horizon")
    page.mouse.click(window["x"] + 130, window["y"] + 38 + 22)
    page.wait_for_timeout(80)
    page.keyboard.type(address)
    page.keyboard.press("Enter")
    return wait_settled(page, timeout)


def wait_settled(page, timeout: float = 45.0) -> dict:
    deadline = time.monotonic() + timeout
    page.wait_for_timeout(60)
    current = status(page)
    while time.monotonic() < deadline:
        browser = current["browser"]
        if browser["phase"] in ("idle", "error") and address_matches(current, browser):
            if browser["phase"] == "error" or browser["pending"] == 0:
                page.wait_for_timeout(120)
                current = status(page)
                if current["browser"]["phase"] in ("idle", "error"):
                    return current
        page.wait_for_timeout(100)
        current = status(page)
    return current


def address_matches(current: dict, browser: dict) -> bool:
    # Error pages can be shown while the old address field text is still
    # selected; the URL field always carries the navigation target.
    return bool(browser["url"]) or current["browser"]["phase"] == "error"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stubs-only", action="store_true")
    args = parser.parse_args()

    server, base = serve_docs()
    origin = base.split("/preview/", 1)[0]
    passed = 0
    errors: list[str] = []

    def check(name: str, condition: bool, detail: object = "") -> None:
        nonlocal passed
        if condition:
            passed += 1
            print(f"ok - {name}")
        else:
            errors.append(f"{name}: {detail}")
            print(f"not ok - {name}: {detail}", file=__import__("sys").stderr)

    try:
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch()

            def page_with_stub(preview_query: str):
                context = browser.new_context(viewport={"width": 1400, "height": 900})
                page = context.new_page()
                calls: list[str] = []
                page.goto(base + preview_query, wait_until="load")
                ready(page)
                page.keyboard.press("Enter")
                page.wait_for_timeout(500)
                open_browser(page)
                return context, page, calls

            def install_routes(context, calls: list[str], delays: dict | None = None):
                delays = delays or {}

                def handler(route, request):
                    url = request.url
                    parsed = urlparse(url)
                    host = parsed.hostname or ""
                    path = parsed.path
                    if host in ("127.0.0.1", "localhost"):
                        # Local proxy-first stub: the preview base ends in
                        # /stubproxy and asks for /stubproxy/fetch?url=...
                        if path.startswith("/stubproxy/"):
                            calls.append("local proxy")
                            target = parse_qs(parsed.query).get("url", [""])[0]
                            if "proxyfirst.test" in target:
                                route.fulfill(
                                    status=200,
                                    content_type="text/html",
                                    headers={"access-control-allow-origin": "*"},
                                    body="<html><head><title>Proxy First</title></head><body><h1>Local Proxy First</h1></body></html>",
                                )
                            else:
                                route.fulfill(status=502, body="stub proxy miss")
                            return
                        route.continue_()
                        return

                    target = ""
                    transport = ""
                    if host == "proxy.cors.dev":
                        transport = "proxy.cors.dev"
                        target = url[len("https://proxy.cors.dev/") :]
                    elif host == "cors.page":
                        transport = "cors.page"
                        target = url[len("https://cors.page/") :]
                    elif host == "api.allorigins.win":
                        transport = "allorigins"
                        target = parse_qs(parsed.query).get("url", [""])[0]
                    else:
                        # Every stub scenario uses a direct fetch that fails
                        # like a CORS-blocked cross-origin request.
                        calls.append("direct")
                        route.abort("failed")
                        return

                    calls.append(transport)
                    scenario = (urlparse(target).hostname or "").split(".")[0]
                    tpath = urlparse(target).path
                    if delays.get((scenario, transport)):
                        time.sleep(delays[(scenario, transport)])

                    def send(status_code: int, body, content_type: str = "text/html"):
                        try:
                            route.fulfill(
                                status=status_code,
                                content_type=content_type,
                                headers={"access-control-allow-origin": "*"},
                                body=body,
                            )
                        except Exception:
                            pass

                    if scenario == "gzip" and transport == "direct":
                        return  # handled before relay parsing below

                    # Asset answers for the first scenario.
                    if scenario == "corsdev":
                        if tpath == "/style.css":
                            send(200, "h1{color:#123456}", "text/css")
                            return
                        if tpath == "/pic.png":
                            send(200, PNG_1X1, "image/png")
                            return
                        if transport == "proxy.cors.dev":
                            send(
                                200,
                                "<html><head><title>CorsDev Page</title>"
                                "<link rel=stylesheet href=/style.css></head><body>"
                                "<h1>Hello Cors Dev</h1><p>Visible relay body</p>"
                                "<img src=/pic.png><a href=/next>Next</a></body></html>",
                            )
                            return
                        send(500, "unexpected relay")
                        return
                    if scenario == "corspage":
                        if transport == "proxy.cors.dev":
                            send(502, "relay down")
                        elif transport == "cors.page":
                            send(
                                200,
                                "<html><head><title>CorsPage Page</title></head><body>"
                                "<h1>Second relay wins</h1></body></html>",
                            )
                        else:
                            send(500, "unexpected relay")
                        return
                    if scenario == "allorigins":
                        if transport == "allorigins":
                            html = (
                                "<html><head><title>AllOrigins Page</title></head><body>"
                                "<p id=x>before</p><script src=/external.js></script>"
                                "<script>document.getElementById('x').textContent='inline ran';</script>"
                                "</body></html>"
                            )
                            send(
                                200,
                                json.dumps({"contents": html, "status": {"http_code": 200}}),
                                "application/json",
                            )
                        else:
                            send(503, "relay down")
                        return
                    if scenario == "slow":
                        if transport == "proxy.cors.dev":
                            send(200, "<html><body><title>Too Slow</title><h1>late</h1></body></html>")
                        elif transport == "cors.page":
                            send(
                                200,
                                "<html><head><title>Slow Fallback</title></head><body>"
                                "<h1>Fallback wins</h1></body></html>",
                            )
                        else:
                            send(500, "unexpected relay")
                        return
                    if scenario == "slowall":
                        send(200, "<html><title>Late</title><h1>late</h1></html>")
                        return
                    if scenario == "dead":
                        if transport == "proxy.cors.dev":
                            send(500, "dead")
                        elif transport == "cors.page":
                            send(404, "not found")
                        else:
                            send(502, "bad gateway")
                        return
                    if scenario == "big":
                        if transport == "cors.page":
                            send(
                                200,
                                "<html><head><title>Recovered After Oversize</title></head>"
                                "<body><h1>Small enough</h1></body></html>",
                            )
                        else:
                            send(200, "x" * 1200)
                        return
                    if scenario == "huge":
                        send(200, "x" * 1200)
                        return
                    if scenario == "proxyfirst":
                        calls.append("unexpected direct")
                        send(500, "should not reach")
                        return
                    send(500, "unknown stub scenario")

                context.route("**/*", handler)

            # ---- 1. direct fails, proxy.cors.dev succeeds -------------------
            context, page, calls = page_with_stub("?relays=on&directTimeout=400&relayTimeout=800&budget=4000")
            install_routes(context, calls)
            current = navigate(page, "https://corsdev.test/page")
            text = page.evaluate("window.__wsmo.browserHtml()")
            log = "\n".join(current["browserLog"])
            check("relay 1 success loads the page", current["browser"]["phase"] == "idle" and "Hello Cors Dev" in text, current["browser"])
            check("relay 1 title is real", "CorsDev Page" in text, text[:120])
            check("relay 1 stylesheet is fetched through the chain", current["browser"]["css"] >= 1, current["browser"])
            check("relay 1 image is fetched through the chain", current["browser"]["images"] >= 1, current["browser"])
            check(
                "direct is tried before proxy.cors.dev",
                calls[:2] == ["direct", "proxy.cors.dev"] or calls[:2] == ["direct", "direct"],
                calls[:6],
            )
            check("the Monitor log names proxy.cors.dev", "via proxy.cors.dev" in log, log[-400:])
            first_log = next((line for line in current["browserLog"] if "https://corsdev.test/page via" in line), "")
            check("the transport log carries status and timing", "HTTP 200" in first_log and "ms" in first_log, first_log)
            last = page.evaluate("window.__wsmo.lastFetch()")
            check("the host exposes the winning transport", isinstance(last, dict) and last.get("transport") == "proxy.cors.dev" and last.get("ok") is True, last)
            context.close()

            # ---- 2. proxy.cors.dev 502, cors.page wins ----------------------
            context, page, calls = page_with_stub("?relays=on&directTimeout=400&relayTimeout=800&budget=4000")
            install_routes(context, calls)
            current = navigate(page, "https://corspage.test/page")
            text = page.evaluate("window.__wsmo.browserHtml()")
            log = "\n".join(current["browserLog"])
            last = page.evaluate("window.__wsmo.lastFetch()")
            check("relay 2 success loads the page", current["browser"]["phase"] == "idle" and "Second relay wins" in text, current["browser"])
            check("a relay 4xx/5xx falls through to cors.page", isinstance(last, dict) and last.get("transport") == "cors.page", last)
            check("the failed relay is logged, not shown as the page", "proxy.cors.dev" in log and "failed" in log and "HTTP 502" not in current["browser"]["error"], log[-500:])
            check("the log names cors.page", "via cors.page" in log, log[-300:])
            context.close()

            # ---- 3. AllOrigins JSON success and inline script ---------------
            context, page, calls = page_with_stub("?relays=on&directTimeout=400&relayTimeout=800&budget=4000")
            install_routes(context, calls)
            current = navigate(page, "https://allorigins.test/page")
            text = page.evaluate("window.__wsmo.browserHtml()")
            log = "\n".join(current["browserLog"])
            last = page.evaluate("window.__wsmo.lastFetch()")
            check("AllOrigins JSON loads the page", current["browser"]["phase"] == "idle" and "AllOrigins Page" in text, current["browser"])
            check("the AllOrigins contents field is used", isinstance(last, dict) and last.get("transport") == "allorigins", last)
            check("inline scripts still run after a relay fetch", "inline ran" in text, text[:300])
            check("external scripts stay off after a relay fetch", not any("external.js" in item for item in calls) and "external" not in text, calls)
            check("the log names allorigins", "via allorigins" in log, log[-300:])
            context.close()

            # ---- 4. slow relay times out, next relay wins -------------------
            context, page, calls = page_with_stub("?relays=on&directTimeout=60&relayTimeout=100&budget=3000")
            install_routes(context, calls, delays={("slow", "proxy.cors.dev"): 0.14})
            current = navigate(page, "https://slow.test/page")
            text = page.evaluate("window.__wsmo.browserHtml()")
            log = "\n".join(current["browserLog"])
            last = page.evaluate("window.__wsmo.lastFetch()")
            check("a slow relay falls through to the next one", current["browser"]["phase"] == "idle" and "Fallback wins" in text, current["browser"])
            check("the slow relay is reported as a timeout", "Timeout" in log and "proxy.cors.dev" in log, log[-500:])
            check("the next relay carries the win", isinstance(last, dict) and last.get("transport") == "cors.page" and last.get("totalMs", 9999) < 1500, last)
            context.close()

            # ---- 5. all relays slow -> timeout error page -------------------
            context, page, calls = page_with_stub("?relays=on&directTimeout=50&relayTimeout=80&budget=260")
            install_routes(
                context,
                calls,
                delays={("slowall", "proxy.cors.dev"): 0.3, ("slowall", "cors.page"): 0.3, ("slowall", "allorigins"): 0.3},
            )
            current = navigate(page, "https://slowall.test/page", timeout=15)
            text = page.evaluate("window.__wsmo.browserHtml()")
            check("all-timeout navigation ends in the error phase", current["browser"]["phase"] == "error", current["browser"])
            check("the timeout reason page is clear", "Timeout" in current["browser"]["error"] and "Page did not load" in text, current["browser"])
            hrefs = [link["href"] for link in current["links"]]
            check("the timeout page has Retry and Open actions", "file:action/browser/retry" in hrefs and "file:action/browser/external" in hrefs, hrefs)
            check("the timeout page is not blank", len(text) > 80 and "<h1>" in text, text[:160])
            context.close()

            # ---- 6. dead relays -> all relays failed -----------------------
            context, page, calls = page_with_stub("?relays=on&directTimeout=200&relayTimeout=400&budget=3000")
            install_routes(context, calls)
            current = navigate(page, "https://dead.test/page")
            text = page.evaluate("window.__wsmo.browserHtml()")
            check("dead relays show the error phase", current["browser"]["phase"] == "error", current["browser"])
            check("the all-relays-failed reason is clear", "All relays failed" in current["browser"]["error"], current["browser"]["error"])
            check("the all-fail page is not blank", "Page did not load" in text and "All relays failed" in text, text[:200])
            check("the log keeps each failed transport", all(name in "\n".join(current["browserLog"]) for name in ("proxy.cors.dev", "cors.page", "allorigins")), current["browserLog"][-6:])
            context.close()

            # ---- 7. oversized body falls through and then reports ----------
            context, page, calls = page_with_stub("?relays=on&maxBytes=300&directTimeout=200&relayTimeout=400&budget=4000")
            install_routes(context, calls)
            current = navigate(page, "https://big.test/page")
            text = page.evaluate("window.__wsmo.browserHtml()")
            last = page.evaluate("window.__wsmo.lastFetch()")
            check("an oversized relay body falls through", current["browser"]["phase"] == "idle" and "Small enough" in text, current["browser"])
            check("oversize is logged as too large", "Too large" in "\n".join(current["browserLog"]), current["browserLog"][-5:])
            check("the small next relay wins after oversize", isinstance(last, dict) and last.get("transport") == "cors.page", last)
            current = navigate(page, "https://huge.test/page")
            text = page.evaluate("window.__wsmo.browserHtml()")
            check("all-oversize navigation reports Too large", current["browser"]["phase"] == "error" and "Too large" in current["browser"]["error"], current["browser"])
            check("the oversize error page is not blank", "Page did not load" in text, text[:160])
            context.close()

            # ---- 8. gzip response is decoded once by fetch ------------------
            # Playwright route.fulfill sends raw bytes and does not run the
            # browser's content decoder, so a real local HTTP server sends a
            # gzip body with Content-Encoding: gzip instead.
            class GzipHandler(SimpleHTTPRequestHandler):
                def log_message(self, format: str, *args: object) -> None:
                    pass

                def do_GET(self) -> None:
                    html = (
                        "<html><head><title>Gzip Page</title></head><body>"
                        "<h1>Decoded gzip</h1></body></html>"
                    )
                    body = gzip.compress(html.encode("utf-8"))
                    self.send_response(200)
                    self.send_header("Content-Type", "text/html")
                    self.send_header("Content-Encoding", "gzip")
                    self.send_header("Content-Length", str(len(body)))
                    self.send_header("Access-Control-Allow-Origin", "*")
                    self.end_headers()
                    self.wfile.write(body)

            gzip_server = ThreadingHTTPServer(("127.0.0.1", 0), GzipHandler)
            threading.Thread(target=gzip_server.serve_forever, daemon=True).start()
            gzip_url = f"http://127.0.0.1:{gzip_server.server_port}/gzip-test.html"
            context = browser.new_context(viewport={"width": 1400, "height": 900})
            page = context.new_page()
            context.route(
                "**/*",
                lambda route, request: route.continue_()
                if (urlparse(request.url).hostname or "") in ("127.0.0.1", "localhost")
                else route.abort("failed"),
            )
            page.goto(base + "?relays=on&directTimeout=400&relayTimeout=800&budget=3000", wait_until="load")
            ready(page)
            page.keyboard.press("Enter")
            page.wait_for_timeout(500)
            open_browser(page)
            current = navigate(page, gzip_url)
            text = page.evaluate("window.__wsmo.browserHtml()")
            last = page.evaluate("window.__wsmo.lastFetch()")
            check("a gzip body is decoded by fetch", current["browser"]["phase"] == "idle" and "Decoded gzip" in text, {"browser": current["browser"], "last": last, "text": text[:200]})
            check("the gzip page comes from the direct transport", isinstance(last, dict) and last.get("transport") == "direct", last)
            check("the gzip body is not double-decoded", "\\x1f\\x8b" not in text and len(text) < 2000, text[:80])
            context.close()
            gzip_server.shutdown()
            gzip_server.server_close()

            # ---- 9. configured local proxy stays first ----------------------
            context = browser.new_context(viewport={"width": 1400, "height": 900})
            page = context.new_page()
            proxy_calls: list[str] = []
            install_routes(context, proxy_calls)
            page.goto(base + "?proxy=" + origin + "/stubproxy&relays=on&directTimeout=200&relayTimeout=400", wait_until="load")
            ready(page)
            page.keyboard.press("Enter")
            page.wait_for_timeout(500)
            open_browser(page)
            current = navigate(page, "https://proxyfirst.test/page")
            text = page.evaluate("window.__wsmo.browserHtml()")
            last = page.evaluate("window.__wsmo.lastFetch()")
            check("a configured local proxy loads the page", current["browser"]["phase"] == "idle" and "Local Proxy First" in text, current["browser"])
            check("the local proxy is the first transport", isinstance(last, dict) and last.get("transport") == "local proxy", last)
            check("no relay or direct fetch is made when the local proxy wins", proxy_calls == ["local proxy"], proxy_calls)
            check("Settings reports relays on", current["browser"].get("relays") is True, current["browser"])
            context.close()

            # ---- 10. relays off leaves direct only and still shows errors ---
            context, page, calls = page_with_stub("?relays=off&directTimeout=300&relayTimeout=400&budget=1000")
            install_routes(context, calls)
            current = navigate(page, "https://dead.test/page")
            check("relays off makes no relay request", all(item == "direct" for item in calls), calls)
            check("relays off reports a network error page", current["browser"]["phase"] == "error" and "Network error" in current["browser"]["error"], current["browser"])
            context.close()

            # ---- 11. live pages through the public relays -------------------
            if not args.stubs_only:
                live_context = browser.new_context(viewport={"width": 1400, "height": 900})
                live_page = live_context.new_page()
                live_page.goto(base + "?relays=on", wait_until="load")
                ready(live_page)
                live_page.keyboard.press("Enter")
                live_page.wait_for_timeout(500)
                open_browser(live_page)
                live_pages = [
                    ("https://example.com/", "Example Domain", "Example Domain"),
                    ("https://news.ycombinator.com/", "Hacker News", "Hacker News"),
                    ("https://www.debian.org/", "Debian", "Debian"),
                    ("https://de.wikipedia.org/wiki/Rust_(Programmiersprache)", "Rust", "Rust"),
                ]
                for url, title_hint, text_hint in live_pages:
                    t0 = time.monotonic()
                    current = navigate(live_page, url, timeout=90)
                    elapsed = time.monotonic() - t0
                    html = live_page.evaluate("window.__wsmo.browserHtml()")
                    log = "\n".join(current["browserLog"])
                    last = live_page.evaluate("window.__wsmo.lastFetch()")
                    check(
                        f"live {url} loads",
                        current["browser"]["phase"] == "idle" and current["browser"]["url"] == url,
                        current["browser"],
                    )
                    check(
                        f"live {url} has a title and visible text",
                        title_hint.lower() in html.lower() and text_hint.lower() in html.lower() and len(html) > 500,
                        {"bytes": len(html), "head": html[:160]},
                    )
                    check(
                        f"live {url} is styled through the chain",
                        current["browser"]["css"] >= 1 or "<style" in html.lower(),
                        current["browser"],
                    )
                    check(
                        f"live {url} names the winning transport in Monitor",
                        any(name in log for name in ("via direct", "via proxy.cors.dev", "via cors.page", "via allorigins")),
                        log[-300:],
                    )
                    print(
                        f"live timing {url}: {elapsed:.2f}s, {len(html)} bytes, transport "
                        f"{last.get('transport') if isinstance(last, dict) else '?'}, "
                        f"css {current['browser']['css']}, images {current['browser']['images']}"
                    )
                live_context.close()

            browser.close()
    finally:
        server.shutdown()
        server.server_close()

    if errors:
        print(f"\n{len(errors)} transport browser check(s) failed", file=__import__("sys").stderr)
        return 1
    print(f"\n{passed} transport browser checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
