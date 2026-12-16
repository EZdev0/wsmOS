# The wsmOS browser

The Browser app is part of the Rust core. It parses real HTML and CSS and
paints the page pixels into the shared framebuffer. The toolbar is Rust chrome,
not page content. The toolbar does not scroll with the document.

The kernel and the browser preview use the same renderer. The kernel Browser
shows built-in `aurora://` pages because the kernel has no NIC and no TLS
stack. The browser preview adds the host fetch path and an optional local fetch
proxy.

## Toolbar

The toolbar has these controls:

- Back and Forward buttons. They move through the session history.
- A Reload button. It loads the current address again.
- An address field. It shows the current URL, or the text you type.
  Clicking or focusing it selects all text, so typing replaces the URL.
  `Ctrl+A` selects all, `Backspace` and `Delete` edit at the caret, `Home` and
  `End` move inside the field, and `Escape` restores the last URL.
- A **Go** button. It loads the text in the address field. An empty or invalid
  address shows a clear reason in the browser and selects the field text; it
  never leaves a blank page.
- An **open in real browser** button. It hands the current address to the
  host's real browser through `host_open_external`. This is window chrome, not
  page content, so the document stays exactly as rendered.
- A loading bar. It fills while the document and its resources load.
- An error page for a failed load. It shows a clear reason, a **Retry**
  control, and an **Open in your browser** action. The reason is also written
  to the Monitor app's browser log. A failed load never leaves a blank white
  page or only a red outline.

The start page is `aurora://start`. It links to the local site. Enter a full
`http://` or `https://` URL to load a network page. A bare host such as
`example.com` becomes `https://example.com`. A relative path such as
`site/index.html` is kept as a local path.

Keyboard:

| Key | Action |
| --- | --- |
| `Ctrl+L` | Focus the address field and select all its text |
| `Ctrl+A` | Select all text in the focused address field |
| `Ctrl+R` | Reload the current address |
| `Enter` | Load the address while the field has focus |
| `Escape` | Leave the field and restore the last URL |
| Arrows, `Home`, `End` | Move the caret in the focused address field |
| `Backspace`, `Delete` | Edit the focused address field at the caret or selection |
| Arrows, `Page Up`, `Page Down`, `Home`, `End` | Scroll the page when the field is not focused |
| Mouse wheel | Scroll the page |

Back, Forward, and Reload keep the existing history. A new address adds one
history entry. The address is capped at 2048 characters.

## What the renderer supports

HTML:

- Headings `h1` to `h6`, paragraphs, divisions, sections, and other block
  elements.
- Inline text, bold, italic, underline, strike-through, and line breaks.
- Ordered and unordered lists with bullets and numbers.
- Tables with header cells, cell padding, borders, and alignment.
- Links. The `:hover` state changes the link colour and background.
- Images with `<img src>` in BMP, PNG, or JPEG format.
- External stylesheets with `<link rel="stylesheet" href="...">`.
- Inline `style` attributes and `<style>` blocks.

Layout uses Taffy 0.16.1: block flow, flex, grid, floats, tables, margins,
padding, borders, min/max sizes, and text measured with the bitmap font. The
full list and the exact versions are in [ENGINE.md](ENGINE.md).

CSS:

- Class, ID, tag, and descendant selectors.
- Colours and backgrounds.
- Borders with width, colour, style, and radius.
- Padding and margins.
- `font-size`, `font-weight`, `line-height`, and `text-align`.
- List bullets and table cell padding.
- Link `:hover`.
- Image scaling to fit the content width.
- Background images from CSS `url()` rules, fetched and decoded like `<img>`.
- Full-page scroll with clipping to the window.

The local site uses these features to show a normal modern page on the cream
surface: `h1` 28 px, `h2` 22 px, `h3` 17 px, a readable line length, and green
underlined links.

## Images

The decoder is pure Rust and builds for `wasm32-unknown-unknown` without a C
toolchain:

- BMP: uncompressed 24-bit and 32-bit.
- PNG: `zune-png`.
- JPEG: `zune-jpeg`.

The header is checked before a decoder allocates. Limits: 8192 px per side,
8,388,608 decoded pixels, and 16 MiB of encoded input. A larger image is
replaced by its alt placeholder; it does not fail the page. Images wider than
the text column scale to fit. The layout caps an image box at 4000 px high, so
a 5000 px tall image decodes and the page still scrolls.

## Script sandbox

The WebAssembly build embeds Boa 0.22 and runs the page's inline scripts
against a live DOM. The API, the selector subset, and every limit are in
[ENGINE.md](ENGINE.md). The important consequences:

- A real click on a link or button dispatches the page listener, and the
  layout updates after the DOM changes.
- `setTimeout` and `clearTimeout` run on the page clock. Timers run at most
  every 50 ms.
- A script that throws is logged in Monitor. The parsed document stays visible.
- A runaway loop is stopped by the loop budget. The desktop keeps responding.

External `<script src>` is not fetched. `<script>` bodies delivered through the
proxy are removed by the proxy's sanitiser, so proxied pages run no scripts;
same-origin pages and fixtures do. This is a documented limit, not an in-OS
notice.

The kernel does not link Boa. Its Browser keeps the built-in pages.

## What the renderer does not support

- External script files, ES modules, `fetch`, `XMLHttpRequest`, `Worker`, web
  storage, cookies, and form submission.
- HTML nesting deeper than 64 levels. Layout and painting are recursive; the
  parser keeps further elements as siblings so a hostile page cannot abort the
  process.
- Audio and video. The media bridge is planned for Stage 2.
- Web fonts. The renderer uses its built-in atlas. The atlas has one weight
  and covers ASCII 32-126; accented letters outside it get a blank half-width
  advance. `font-weight` is parsed but bold text may not look heavier.
- Remote assets other than the document, its external stylesheets, `<img>`
  images, and CSS `url()` images.
- CSS `@import`.
- Network access in the kernel.

## Real pages and the transport chain

A plain browser `fetch` is subject to CORS. Many sites do not send
`Access-Control-Allow-Origin`, so the direct path cannot read their HTML. The
host therefore runs every non-local HTTP(S) request, page and subresource
alike, through an ordered chain:

1. A configured local proxy, when `?proxy=` or the stored setting is set.
2. Direct `fetch`.
3. `https://proxy.cors.dev/<URL>`.
4. `https://cors.page/<URL>`.
5. `https://api.allorigins.win/get?url=<encoded>` (JSON `contents` field).

Direct has a 10 s timeout; each relay and a local proxy get 20 s. A navigation
has a 30 s total budget and a 6 MiB body limit. A failed or slow transport
never blocks the next one, and a relay 4xx/5xx counts as a failed transport.
Requests are GET only, with no cookies, credentials, or `Authorization` header.
`fetch` decodes gzip once; the host never decodes it again. Each attempt is
logged in Monitor with transport name, status, and timing. Nothing about relays
appears in the page content or OS chrome.

The public relays and the local proxy can see the URLs you load. A relay serves
untrusted HTML and never runs its own scripts. Add `?relays=off`, set
`wsmo.relays.v1` to `off`, or switch **Online relays** off in Settings to use
direct fetch only. Read [NETWORK.md](NETWORK.md) for the full contract and
privacy costs.

An explicit local proxy stays first. To run it:

```sh
make proxy
./tools/proxy/target/release/wsm-fetch-proxy --port 8788
# open http://localhost:3000/preview/?proxy=http://127.0.0.1:8788
```

It fetches only public HTTP(S) URLs on ports 80 and 443 by default, removes
`<script>`, `on*` attributes, `javascript:` URLs, meta refresh, and cookies,
rewrites links, forms, `<img>`, stylesheets, and CSS `url()` values through the
proxy, adds `Access-Control-Allow-Origin: *`, and caps a response at 3 MiB and
10 seconds. Relative local files stay direct even when the proxy is set.

Read [the proxy README](../tools/proxy/README.md) for flags and endpoints and
[SECURITY.md](../tools/proxy/SECURITY.md) for the threat boundary. The proxy is
a development tool, not an anonymity service. Its DNS-rebinding TOCTOU risk is
documented and not fixed.

## YouTube and script-heavy pages

YouTube is fetched and rendered. Its real HTML, CSS, and images go through
Taffy and the sandbox; the page never becomes a wall of text about the engine.
Playback cannot work: the official player needs DOM media, DRM, and protected
stream URLs, and YouTube's terms forbid a third-party player. The toolbar's
open-in-real-browser button starts the host browser for the current address.

A script-heavy page that returns only a shell renders that shell. If the page
script builds the rest, the sandbox builds it too. If a script fails, the
already parsed content stays and the reason is logged in Monitor.

## Why YouTube cannot play

The official YouTube player is JavaScript and DOM media. Streams use signed
URLs and player tokens that the page script obtains. A browser `fetch` cannot
read the media cross-origin, and YouTube's terms do not allow a separate player
that bypasses the page. wsmOS has no media pipeline or codec stack. wsmOS does
not fake a frame.

Stage 2 plans a host media bridge for a plain MP4 or WebM URL, not for YouTube.
See [ROADMAP.md](ROADMAP.md).

## The fetch path

The Rust session owns the request state. The host owns the socket. The path is:

1. The session sets the page to loading and queues a resource with an ID.
2. `desktop_tick(ms)` drains the queue and calls the Wasm import:

   ```text
   env.host_fetch(id, ptr, len)
   ```

   `ptr` and `len` point to the UTF-8 URL inside WebAssembly memory.
3. `docs/preview/host.js` decodes the URL. With a proxy it maps documents to
   `/fetch?url=` and assets to `/asset?url=`. Without one it resolves a relative
   URL against the preview origin and allows only `http:` and `https:`.
4. The host calls `fetch` with `credentials: "same-origin"` and
   `redirect: "follow"`. A same-origin request therefore carries the preview
   session cookie. A cross-origin request still needs CORS headers.
5. The host copies the bytes into WebAssembly memory with `aur_alloc`. It calls
   the export:

   ```text
   aurora_fetch_result(id, ok, ptr, len)
   ```

   `ok` is 1 for a document and 0 for a failure. On failure, the bytes hold a
   short reason. The host frees the buffer.
6. The session matches the ID to its queued resource. A document is parsed,
   its inline scripts run in the sandbox, its DOM is serialised back, and the
   Taffy layout runs. Its external stylesheets, `<img>` images, and CSS `url()`
   images are queued as new resources. A stylesheet is added to the page. An image is decoded from its
   bytes and added under its raw `src`.
7. When the queue is empty, the page leaves the loading state. A failed
   stylesheet or image completes the load with a fallback; it cannot leave the
   spinner running.

A navigation to a new document starts a new resource set. Known stylesheets
and images are reused when their URL or source matches.

## The local site

`docs/preview/site/` is small and has no network dependency:

```text
index.html             Tideglass Studio, home page with an image, list, and cards
page-two.html          Field Notes with a data table
page-three.html        Studio page with a second image and details
style.css              One shared stylesheet for all three pages
img/coast.bmp          480x270 24-bit BMP
img/studio.bmp         480x270 24-bit BMP
image-test.html        PNG and JPEG proof page
img/pattern.png        96x96 PNG fixture
img/pixels.jpg         48x32 JPEG fixture
img/tall.png           8x5000 tall-image guard
test-*.html            Hostile and fallback fixtures
chain-01..24.html      A 24-step local link chain
```

The start page links to `site/index.html`. The site navigation links all three
pages. The browser resolves these relative links in the session, so the site
works when the preview is served from any path. The site uses no JavaScript
and no remote URL.

## Errors and the Monitor log

There is no notice page about the engine or relays inside the OS. A failed
document shows an error page in the page area:

- A clear reason line: `Address invalid`, `Network error`, `All relays failed`,
  `HTTP error`, `Timeout`, or `Too large`.
- A **Retry** control that repeats the failed address.
- An **Open in your browser** action that hands the address to the host.
- One Monitor **Browser log** line per transport attempt with status and time,
  for example `fetch https://example.com/: via proxy.cors.dev, HTTP 200,
  120 ms`.

An empty or invalid address keeps focus in the field with all text selected and
shows `Address invalid`; it never replaces the page with a blank document.

Inline page scripts can still fail or stop; those log lines are `js script 1:
...` and `stopped by the loop budget`. Failed resources and external opens also
log there. The status JSON exposes the log as `browserLog` for the tests.

Common failure reasons:

| Reason | Cause |
| --- | --- |
| `Address invalid` | Empty field, malformed address, or an unknown `aurora://` page |
| `Network error` | Direct fetch and every transport failed without a timeout, or relays are off |
| `All relays failed` | Every relay failed, including HTTP errors, when all transports fail |
| `HTTP error` | The winning transport returned an HTTP 4xx/5xx |
| `Timeout` | The navigation hit its total budget or every attempt timed out |
| `Too large` | The response exceeded the 6 MiB body limit |
| `stopped by the loop budget` | A page script exceeded 500,000 loop iterations |

## Tests

`python3 os/tests/wasm_smoke.py` calls the real module under Wasmtime. It covers
61 checks, including the browser fetch state, the error page for a failed
document, the script list, a click, a timer, the runaway budget, the external
open button, image decoding, and the desktop session.

`make preview-browser` builds the proxy and runs four Chromium suites:

- `os/tests/transport_browser.py` runs 58 checks: 42 stub checks for chain
  order, timeout, budget, size, gzip, all-fail, error page, Settings, and the
  local proxy first; then 16 live-network checks on example.com, Hacker News,
  Debian, and the Wikipedia Rust article for title, text, styling, Monitor
transport, and Enter-to-paint timing.
- `os/tests/preview_browser.py` runs 152 app, keyboard, and hostile-input
  checks. It opens every app, uses the main action, resizes, moves, and closes
  the window, and covers focus loss, empty and 4 KB fields, control characters,
  invalid UTF-8, a 2 KB URL, a 20-step chain, a 200-row table, a 5000 px image,
  rapid clicks, outside clicks, and a drag past the edge. It reports peak heap,
  peak WASM memory, and the slowest frame; a frame above 33 ms at 1x fails.
- `os/tests/proxy_browser.py` runs 15 checks against a local proxy and real
  sites: Debian, Wikipedia, a proxied local page, a CSS image, YouTube's real
  page or a network error, and the host open bridge.
- `os/tests/engine_browser.py` runs 36 checks for the Taffy and Boa fixture
  gate: JS-built list, click, timer, DOM mutation, throwing script, runaway
  loop, 4000 nodes, 300 links, flex, grid, table, and article, at 1024x768 and
  412x915. It writes the ten engine captures to `docs/images/engine/`.

`python3 os/tests/layout_similarity.py` writes the Chromium reference, the OS
render, the difference image, and the pixel share to `docs/images/engine/`.

Proof images are in `docs/images/browser/`:
`proxied-page-1024x768.png`, `proxied-page-412x915.png`,
`youtube-page-1024x768.png`, `youtube-page-412x915.png`,
`png-image-page-1024x768.png`, `png-image-page-412x915.png`,
`proxy-running-1024x768.png`, and `proxy-running-412x915.png`.
