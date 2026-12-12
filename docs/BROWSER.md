# The wsmOS browser

The Browser app is part of the Rust core. It parses real HTML and CSS and
paints the page pixels into the shared framebuffer. The toolbar is Rust chrome,
not page content. The toolbar does not scroll with the document.

The kernel and the browser preview use the same renderer. The kernel Browser
shows built-in `aurora://` pages because the kernel has no NIC and no TLS
stack. The browser preview adds the network fetch path.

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
history entry.

## What the renderer supports

HTML:

- Headings `h1` to `h6`, paragraphs, divisions, sections, and other block
  elements.
- Inline text, bold, italic, underline, strike-through, and line breaks.
- Ordered and unordered lists with bullets and numbers.
- Tables with header cells, cell padding, borders, and alignment.
- Links. The `:hover` state changes the link colour and background.
- Images that use a BMP source and an `<img>` tag.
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
- Full-page scroll with clipping to the window.

The local site uses these features to show a normal modern page on the cream
surface: `h1` 28 px, `h2` 22 px, `h3` 17 px, a readable line length, and green
underlined links.

## What the renderer does not support

- JavaScript. The session removes every `<script>` block before it parses the
  document. Scripts never run.
- Forms, inputs, buttons, and form submission.
- Audio and video.
- Web fonts. The renderer uses its built-in atlas. The atlas has one weight, so
  `font-weight` is parsed but bold text may not look heavier.
- PNG and JPEG. Only BMP images decode.
- Images from CSS `url()` rules. Only `<img src>` images are fetched.
- Remote assets other than the document, its external stylesheets, and its
  `<img>` images.
- Network access in the kernel.

## The fetch path

The Rust session owns the request state. The host owns the socket. The path is:

1. The session sets the page to loading and queues a resource with an ID.
2. `desktop_tick(ms)` drains the queue and calls the Wasm import:

   ```text
   env.host_fetch(id, ptr, len)
   ```

   `ptr` and `len` point to the UTF-8 URL inside WebAssembly memory.
3. `docs/preview/host.js` decodes the URL. It resolves a relative URL against
   the preview origin and allows only `http:` and `https:`.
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
   of scripts, parsed, and laid out. Its external stylesheets and `<img>`
   images are queued as new resources. A stylesheet is added to the page. A BMP
   image is decoded and added under its raw `src`.
7. When the queue is empty, the page leaves the loading state.

A navigation to a new document starts a new resource set. Known stylesheets
and images are reused when their URL or source matches.

## The local site

`docs/preview/site/` is small and has no network dependency:

```text
index.html          Tideglass Studio, home page with an image, list, and cards
page-two.html       Field Notes with a data table
page-three.html     Studio page with a second image and details
style.css           One shared stylesheet for all three pages
img/coast.bmp       480x270 24-bit BMP
img/studio.bmp      480x270 24-bit BMP
```

The start page links to `site/index.html`. The site navigation links all three
pages. The browser resolves these relative links in the session, so the site
works when the preview is served from any path. The site uses no JavaScript
and no remote URL.

## Errors and retry

A document failure shows an error page. The page has:

- The heading **This page could not be loaded**.
- The URL that failed.
- The reason from the host, such as `Failed to fetch`, `HTTP 403`, or a TLS
  message.
- A **Retry** link and a **Browser start page** link.
- A short note that the host did not return a usable document.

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

## CORS and TLS limits

- A cross-origin page must send `Access-Control-Allow-Origin` for the preview
  origin. Without it, the browser blocks the response and the error page shows
  `Failed to fetch`.
- The host does not proxy requests. The browser enforces CORS and TLS.
- A self-signed or expired certificate fails before the Rust core sees bytes.
- The host cannot tell CORS from DNS, TLS, or offline failure. The reason is
  therefore general.
- The kernel has no network path. Its Browser stays on built-in pages.

## Tests

`python3 os/tests/wasm_smoke.py` calls the real module under Wasmtime. It opens
`site/index.html`, checks the host request, delivers the HTML, checks the
stylesheet and image requests, delivers a BMP, and checks the settled page.
It also delivers a failure and checks the error state and reason.

`make preview-browser` drives the real host in Chromium. It loads the local
site by a link click, checks the stylesheet and image, follows a link to page
two, and checks a blocked fetch shows the error page.
