# The layout and script engine

The Browser app runs two real engines instead of a hand layout and a notice
page:

- **Taffy 0.16.1** (DioxusLabs) lays out blocks, flex lines, grids, tables,
  floats, margins, padding, borders, min/max sizes, and wrapped text.
- **Boa 0.22.0** (boa-dev) executes the page's inline scripts inside a bounded
  sandbox in the WebAssembly build, against a small DOM and window layer that
  lives in `os/crates/aurora/src/js.rs`.

Both crates are pure Rust. Neither one needs a C toolchain, a build script with
a C compiler, or a third-party browser. The kernel does not link Boa: it has no
`std`, and the kernel Browser keeps its built-in `aurora://` pages.

## Why these crates

| Need | Crate | Version | Reason |
| --- | --- | --- | --- |
| CSS layout | `taffy` | 0.16.1 | Block, flex, grid, float, and content sizing in one tree; `no_std` with `alloc`; a measure callback for text. |
| JavaScript | `boa_engine` | 0.22.0 | Pure Rust and builds for `wasm32-unknown-unknown`; `runtime_limits_mut` stops runaway loops; no JS glue or `wasm-bindgen` imports. |

`rquickjs` was the alternative. Its QuickJS C source needs `clang` in the WASM
pipeline and imports one host function. The repository has no C toolchain in
CI, and the extra native build step would break the "Rust only" module. Boa
keeps the module to the same two host imports as before (`host_fetch`,
`host_open_external`).

`getrandom` is the only other new dependency. Boa uses it for `Math.random`.
The WASM crate provides a deterministic xorshift implementation through
`__getrandom_v03_custom`, so the module needs no `crypto` import and no
`wasm-bindgen` glue. It is not a cryptographic generator and is used only by
`Math.random` inside the page sandbox.

## Layout

`os/crates/aurora/src/layout.rs` builds one Taffy tree per document:

- `Display` supports block, inline, inline-block, flex, grid, table, list item,
  and none.
- Margins, padding, borders, `box-sizing`, width, height, min/max width, and
  min/max height use CSS lengths and percentages.
- Flex has direction, wrap, grow, shrink, basis, gap, justify, and align.
- Grid has explicit columns, `fr` and pixel tracks, gaps, and column spans.
- Text is measured with the real bitmap font. The measure callback returns
  min-content and max-content widths, and Taffy breaks lines at the available
  width. A word wider than the line is split by character.
- Tables build their own Taffy subtree with column widths and cell borders.
- Floats are placed by `taffy`'s float layout, not by a fixed left column.
- Images keep their decoded pixel size, scaled by CSS width/height or the
  content width.

The painter walks the same tree. `Layout::links` records clickable rectangles,
`Layout::js_boxes` records block elements with a live script handler, and
`Layout::node_boxes` records inline controls (a button, an input, or an inline
element with a handler) so a real click can reach the listener.

An empty block keeps its styled size. The measure callback returns a zero
content size for a non-text leaf, and Taffy then applies the box's own width,
height, padding, and border. A table cell treats `height` as a minimum, so
wrapped lines are never clipped. The obsolete `<center>` element centers a
shrink-to-fit table on a whole pixel.

## The script sandbox

The sandbox exposes this API to a page:

- `window`, `document`, `console.log/warn/error`
- `setTimeout`, `clearTimeout` with millisecond deadlines on the page clock
- `addEventListener` for `click` on elements and on `document`
- `querySelector` and `querySelectorAll` for tag, `#id`, `.class`,
  descendant, `[attr]`, and `[attr=value]` selectors
- `getElementById`
- `textContent`, `innerHTML` (set as plain text, never parsed as markup)
- `classList.add/remove/toggle/contains`
- `style.color`, `style.background`, `style.backgroundColor`, `style.display`
- `location.href`, `location.pathname`, `history.pushState` (a no-op)
- `createElement`, `appendChild`, `removeChild`, `parentNode`, `children`,
  `setAttribute`, `getAttribute`, `removeAttribute`

Inline scripts run in document order after the DOM exists. A script that
throws is logged, and the page keeps the markup that was already parsed.
`<script src>` is not fetched: the module has no subresource loader for
scripts, and the limitation is documented instead of hidden.

After a script changes the DOM, the engine serialises the document back to
HTML. Stable `data-js` attributes map DOM nodes to layout boxes, so the next
Taffy pass sees the new nodes and a click can find the same listener again.

### Budget and limits

| Limit | Value | Effect |
| --- | --- | --- |
| Loop iterations per script entry | 500,000 | Boa throws `RuntimeLimitError`; the error line reaches the Monitor log as `stopped by the loop budget` |
| Recursion depth | 256 | Deep recursion throws instead of growing the native stack |
| Interpreter stack | 256 KiB | Bounds the VM stack |
| Script size | 512 KiB | Larger inline scripts are skipped with a log line |
| DOM nodes | 20,000 | New nodes past the cap are refused, and the engine logs it |
| DOM string | 64 KiB | `textContent` and `innerHTML` truncate |
| HTML nesting | 64 levels | Deeper elements stay siblings of the last kept node; recursive layout cannot exhaust the stack |
| Log lines | 200 | The Monitor log keeps the newest 50 browser lines |
| Timers | 64 | Extra timers are ignored |

There is **no per-script JavaScript heap quota**. Boa 0.22 has loop, stack,
and recursion limits, but no allocation limit. The DOM caps above bound the
document, and the host gives the WASM module a memory maximum; a script that
allocates a very large array before it reaches the loop budget can still make
the module grow until that maximum. This is an honest limit, not a claim of a
hard heap cap.

The module reserves 40 MiB of linear memory at desktop start. Without it,
`memory.grow` inside a page load showed up as a single 35-70 ms frame in the
Chromium gate, at a different app each run. The reserve stays with the module
and is reused, so the reported peak is about 42 MiB and no frame pays the
growth. Desktop start also builds, lays out, and paints one small document
with flex, grid, a table, and wrapped text. The WebAssembly host compiles
functions lazily, so this puts the one-time layout and paint compile on the
boot screen instead of the first Browser open.

The module has one network path: `host_fetch`. The host adds `desktop_log`
for transport log lines and `desktop_relays` for the Online relays setting;
the page sandbox cannot call either. The sandbox has no `fetch`,
`XMLHttpRequest`, `WebSocket`, `Worker`, or `importScripts`. A page cannot
open a socket, read the VFS, or start a process.

## YouTube and media

YouTube is fetched and rendered like any other page. Its real HTML, CSS, and
images go through the layout engine and the script sandbox. Playback is still
impossible: the player needs `MediaSource`, DRM, and protected stream URLs, and
third-party players are not allowed by YouTube's terms. There is no notice
page. The window toolbar has an **open in real browser** button that hands the
current address to the host, where a real browser starts.

Stage 2 is planned, not implemented: a host media bridge that decodes an MP4
or WebM URL outside the sandbox and streams RGBA frames plus audio buffers into
a Player app. See [ROADMAP.md](ROADMAP.md).

## Evidence

- `os/tests/engine_browser.py` loads 13 fixtures through the real Browser,
  reads the rendered DOM, samples painted pixels for the flex and grid rows,
  clicks a real link, runs a timer, checks the runaway loop, loads 4000 nodes
  and 300 links, and checks a throwing script. It reports 36 checks.
- The same suite writes five captures at 1024x768 and five at 412x915:
  `wikipedia-rust`, `js-list`, `click-reaction`, `flex`, and `grid`.
- `os/tests/layout_similarity.py` renders the same page in Chromium and in the
  OS at the same content size, writes both screenshots and a difference image,
  and reports the share of pixels within an RGB tolerance of 32 for Wikipedia,
  Debian, and the flex fixture. The OS capture is the 974x534 document area of
  the maximized Browser inside a 1024x768 frame; Chromium uses the same 974x534
  viewport. The comparison runs on a half-scale copy (487x267).

| Page | Share within tolerance 32 | Mean channel error |
| --- | --- | --- |
| German Wikipedia, Rust article | 84.57% | 22.81 |
| Debian home page | 40.77% | 94.92 |
| Flex fixture | 95.62% | 8.09 |

The raw numbers are in `docs/images/engine/similarity.json`, with the OS render,
Chromium reference, and difference image next to it. They are evidence of the
gap, not a pass threshold. Font faces, the one-weight atlas, missing web fonts,
and the unsupported CSS subset (position, media queries, some grid templates)
explain the rest, especially on Debian. The flex fixture, which uses only the
supported subset, is the control.
- `make wasm` measures the module size: the module was 984,537 bytes before
  Boa and is **9,158,849 bytes** with Taffy, Boa, and the error/transport
  support (release, SIMD128). The
  growth is the interpreter. `make preview` proves the committed copy answers
  the current ABI.
