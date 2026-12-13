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
- A **Go** button. It loads the text in the address field.
- A loading bar. It fills while the document and its resources load.
- An error state. The field border turns red.

The start page is `aurora://start`. It links to the local site. Enter a full
`http://` or `https://` URL to load a network page. A bare host such as
`example.com` becomes `https://example.com`. A relative path such as
`site/index.html` is kept as a local path.

Keyboard:

| Key | Action |
| --- | --- |
| `Ctrl+L` | Focus the address field and copy the current URL into it |
| `Ctrl+R` | Reload the current address |
| `Enter` | Load the address while the field has focus |
| `Escape` | Leave the field and restore the current URL |
| Arrows, `Page Up`, `Page Down`, `Home`, `End` | Scroll the page |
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

## What the renderer does not support

- JavaScript. The session removes every `<script>` block before it parses the
  document. Scripts never run.
- Forms, inputs, buttons, and form submission.
- Audio and video.
- Web fonts. The renderer uses its built-in atlas. The atlas has one weight, so
  `font-weight` is parsed but bold text may not look heavier.
- Remote assets other than the document, its external stylesheets, `<img>`
  images, and CSS `url()` images.
- CSS `@import`.
- Network access in the kernel.

## Real pages and the fetch proxy

A plain browser `fetch` is subject to CORS. Many sites do not send
`Access-Control-Allow-Origin`, so the direct path cannot read their HTML. The
preview therefore supports a local proxy.

```sh
make proxy
./tools/proxy/target/release/wsm-fetch-proxy --port 8788
# open http://localhost:3000/preview/?proxy=http://127.0.0.1:8788
```

The proxy:

- Fetches only public HTTP(S) URLs on ports 80 and 443 by default.
- Removes `<script>`, `on*` attributes, `javascript:` URLs, meta refresh, and
  cookies.
- Rewrites links, forms, `<img>`, stylesheet links, and CSS `url()` values so
  they return through the proxy.
- Adds `Access-Control-Allow-Origin: *`.
- Caps a response at 3 MiB and the whole request at 10 seconds by default.

The page itself must be opened with the `?proxy=` query. Without the query the
preview uses direct `fetch`, and the offline site still works. Relative local
files stay direct even when the proxy is set.

Read [the proxy README](../tools/proxy/README.md) for flags and endpoints and
[SECURITY.md](../tools/proxy/SECURITY.md) for the threat boundary. The proxy is
a development tool, not an anonymity service. Its DNS-rebinding TOCTOU risk is
documented and not fixed.

## JavaScript-only pages

A page that needs scripts cannot render honestly. The session detects these
cases and shows a blocked page instead of an empty document:

- YouTube hosts are blocked before any fetch. The page states that video
  playback cannot run inside wsmOS.
- A document with a `<noscript>` gate, an app-root marker (`id="root"`,
  `id="app"`, `data-reactroot`, `ng-app`, `__next_data__`), or very little
  visible text plus scripts shows the blocked page.

The blocked page names the site and reason and offers two actions:

- **Open in your browser** queues a host bridge request. In the WASM preview the
  adapter drains it during the real pointer or key event, so the browser keeps
  the user gesture and may open a tab. The page then stays visible.
- **Try again** reloads the URL.

The kernel has no host browser to open. Its blocked page keeps the explanation
and the retry action.

This is not a full browser. Sites that render some server HTML but need
scripts for the rest can still look incomplete; the browser does not invent
content and does not run the script.

## Why YouTube cannot play

The official YouTube player is JavaScript and DOM media. Streams are protected
and use signed URLs and player tokens that the page script obtains. A browser
`fetch` cannot read the media cross-origin, and YouTube's terms do not allow a
separate player that bypasses the page. wsmOS has no script engine, DOM, media
pipeline, or codec stack. A frame-decoding bridge would be a new media product,
not a browser fix, and would still need permitted stream access.

The honest result is the blocked page with **Open in your browser**. No video
is faked, and no empty player is drawn.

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
6. The session matches the ID to its queued resource. A document is stripped
   of scripts, checked for a JavaScript gate, parsed, and laid out. Its external
   stylesheets, `<img>` images, and CSS `url()` images are queued as new
   resources. A stylesheet is added to the page. An image is decoded from its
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

## Errors, blocked pages, and retry

A document failure shows an error page. The page has:

- The heading **This page could not be loaded**.
- The URL that failed.
- The reason from the host, such as `Failed to fetch`, `HTTP 403`, or a TLS
  message.
- A **Retry** link and a **Browser start page** link.
- A short note that the host did not return a usable document.

A JavaScript-only site shows a different page: what blocked it, why, **Open in
your browser**, and **Try again**.

The window is never blank. A stylesheet or image failure does not replace the
document. The document stays visible with its fallback style or an image
placeholder.

Common reasons:

| Reason | Cause |
| --- | --- |
| `Failed to fetch` | Offline, DNS failure, TLS failure, blocked request, or a CORS rejection |
| `HTTP 403` | The server refused the request, or the preview session is not authorised |
| `HTTP 404` | The path does not exist on the server |
| `Only http and https addresses can be fetched` | A non-network scheme reached the host bridge |
| YouTube/JavaScript message | The page needs scripts that wsmOS does not run |

## Tests

`python3 os/tests/wasm_smoke.py` calls the real module under Wasmtime. It covers
53 checks, including the browser fetch state, a failed resource that must settle
the spinner, the blocked external-open queue, image decoding, and the desktop
session.

`make preview-browser` builds the proxy and runs two Chromium suites:

- `os/tests/preview_browser.py` runs 146 app, keyboard, and hostile-input
  checks. It opens every app, uses the main action, resizes, moves, and closes
  the window, and covers focus loss, empty and 4 KB fields, control characters,
  invalid UTF-8, a 2 KB URL, a 20-step chain, a 200-row table, a 5000 px image,
  rapid clicks, outside clicks, and a drag past the edge. It reports peak heap,
  peak WASM memory, and the slowest frame; a frame above 33 ms at 1x fails.
- `os/tests/proxy_browser.py` runs 16 checks against a local proxy and real
  sites: Debian, Wikipedia, a proxied local page, a CSS image, YouTube's blocked
  page, and the host open bridge.

Proof images are in `docs/images/browser/`:
`proxied-page-1024x768.png`, `proxied-page-412x915.png`,
`youtube-blocked-1024x768.png`, `youtube-blocked-412x915.png`,
`png-image-page-1024x768.png`, `png-image-page-412x915.png`,
`proxy-running-1024x768.png`, and `proxy-running-412x915.png`.
