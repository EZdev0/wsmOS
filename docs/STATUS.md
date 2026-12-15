# Current status

**Milestone 0.4 - real pages, image formats, and hostile-input tests.** Updated
13 December 2026.

The repository builds a Rust x86_64 kernel, a GRUB BIOS ISO, and a Rust
WebAssembly C-ABI module. QEMU boots the direct Multiboot ELF, the real
`grub-mkrescue` ISO, and the forced `grub-mkimage` + `xorriso` fallback. The
shared core runs the desktop, the browser fetch path, and the animation clock.

- Repository: <https://github.com/EZdev0/wsmOS>
- Preview: <https://ezdev0.github.io/wsmOS/preview/>
- CI: [`.github/workflows/ci.yml`](../.github/workflows/ci.yml)
- Testing: [testing matrix](TESTING.md)
- Browser: [browser notes](BROWSER.md)
- Layout and script engine: [engine notes](ENGINE.md)
- Fetch proxy: [proxy notes](../tools/proxy/README.md),
  [security limits](../tools/proxy/SECURITY.md)
- Animations: [animation notes](ANIMATIONS.md)
- Boot instructions: [booting](BOOTING.md)
- Merge evidence: [merge record](MERGE.md), [audit](AUDIT.md)
- CI evidence: [CI record](CI.md)
- Fixed incidents: [error ledger](ERRORS_AND_FIXES.md)

## Build and run

```sh
make verify          # format, Clippy, tests, docs, proxy, WASM, ISO, QEMU
make preview         # build the preview module and run the Wasmtime checks
make proxy           # build the Rust fetch proxy
make preview-browser # app/hostile and proxied-page Chromium suites
make qemu-test       # direct ELF boot
make qemu-iso        # GRUB ISO boot
```

## What this milestone adds

- Real pages through the optional Rust fetch proxy:
  - `/fetch` for documents, `/asset` for stylesheets and images.
  - Scripts, cookies, event attributes, and `javascript:` URLs are removed.
  - Relative links, images, stylesheets, and CSS `url()` values are rewritten.
  - `Access-Control-Allow-Origin: *` removes the CORS limit for the preview.
  - Public HTTP(S) only, 3 MiB body cap, 10 second timeout, redirect and
    private-address checks, and a documented DNS-rebinding limit.
  - The preview works with `?proxy=http://127.0.0.1:8788` and without it.
- Pure-Rust PNG and JPEG decoding next to BMP:
  - `zune-png` and `zune-jpeg`, with no C dependency and a clean WASM build.
  - Header and pixel limits before allocation; a bad image falls back to alt
    text and cannot fail the page.
  - CSS `url()` images use the same fetch path.
- Real layout and a script sandbox:
  - Taffy 0.16.1 replaces the hand layout: block, flex, grid, floats, tables,
    min/max sizes, and text measured with the real font.
  - Boa 0.22.0 runs inline page scripts in the WebAssembly build against a
    small DOM/window API. Real clicks reach listeners, timers run, and DOM
    mutation relayouts.
  - A runaway loop stops at 500,000 iterations and is logged in Monitor; the
    desktop stays responsive.
  - No notice page remains. A failed load keeps the last good document and
    logs the reason. YouTube is fetched and rendered; playback stays out.
  - The toolbar hands the current address to the host browser.
- A larger Chromium gate:
  - Every app opens, uses its main action, resizes, moves, and closes.
  - Keyboard shortcuts, typing, Escape, Tab, arrows, and focus loss.
  - Hostile input: empty and 4 KB fields, control characters, invalid UTF-8, a
    2 KB URL, a 20-step chain, a huge page, a 200-row table, a 5000 px image,
    rapid clicks, outside clicks, and a drag past the edge.
  - Peak heap, peak WASM memory, and slowest frame are reported. A frame above
    33 ms at 1x CPU fails the run.
- Engine evidence: five fixtures and the Wikipedia Rust article at 1024x768
  and 412x915, plus Chromium-vs-OS comparisons and difference images for
  Wikipedia, Debian, and the flex fixture in `docs/images/engine/`.
- New proof images at 1024x768 and 412x915: a real proxied Debian page, the
  fetched YouTube page, the PNG image page, and the proxy status page.

## Test state

| Layer | Status |
| --- | --- |
| Host unit and integration tests | 171 + 20 with the script feature and 163 + 20 without it under `make test` |
| Wasmtime ABI checks | 61 passed under `make wasm` |
| Chromium app and hostile suite | 148 checks passed |
| Chromium proxy and real-page suite | 15 checks passed |
| Chromium engine fixture gate | 36 checks passed (`os/tests/engine_browser.py`) |
| QEMU kernel checks | 67 passed with `--app-screenshots` |
| Rust fetch proxy tests | 13 unit + 10 integration passed |
| Repository and documentation checks | Green |

The slowest frame in the final app run was 25.0 ms; the 33 ms guard passed with
no slow frame. Peak WASM memory was 44,367,872 bytes and peak JS heap was
11,200,000 bytes. The numbers come from the host stats in the same run, not
from an estimate. The module reserves 40 MiB at start so a page load does not
pay a memory-growth stall. The run warms one app once and does not count
Playwright screenshots (which start a second renderer) in the frame window.

## Known limits

- Inline scripts only. `<script src>` is not fetched, and there is no `fetch`,
  form submission, worker, web storage, or cookie API in the sandbox.
- The sandbox has loop/stack/recursion/script-size/DOM caps but **no
  per-script JavaScript heap quota**. See [ENGINE.md](ENGINE.md).
- The fetch proxy still removes scripts; proxied pages therefore run no page
  scripts. Same-origin pages and fixtures do.
- No forms, media, web fonts, or CSS `@import`. Media is Stage 2.
- YouTube cannot play video inside wsmOS. The open-in-browser button is the
  supported path. Its page content now renders normally.
- The fetch proxy is a local development tool. No login state, no anonymity,
  no internet exposure, and a documented DNS-rebinding risk.
- Cross-origin direct fetches still need CORS when the proxy is not used.
- The kernel has no NIC, no TLS, no mouse driver, and no persistent disk.
- The font atlas has one weight and ASCII 32-126 coverage. Accented letters
  outside that range get a blank half-width advance; parsed bold text may not
  look heavier.
- The kernel is a single-privilege ring-0 prototype. It has no process
  isolation and no UEFI or SMP boot.

## Preview hosting

GitHub Pages serves the site from `main` + `/docs`. The live pages are
<https://ezdev0.github.io/wsmOS/> and
<https://ezdev0.github.io/wsmOS/preview/>. The site entry is
`docs/index.html`; the preview entry is `docs/preview/index.html`. Pages cannot
run a local proxy. The deployed preview therefore loads pages that send CORS
headers, the built-in pages, and the offline site; a visitor who wants any page
runs the proxy locally.

## Next milestone

Add a VirtIO network driver and a minimal TLS path to the kernel, then a PS/2
or VirtIO mouse driver and a persistent filesystem. The kernel Browser can then
use the same fetch model as the preview. The Stage 2 host media bridge (MP4 and
WebM, frames and audio into a Player app) is planned separately; page scripts,
forms, and general browser compatibility stay bounded by the sandbox API.

## Out of scope

DRM, general-purpose browser compatibility, and YouTube playback are out of
scope. Forms and most DOM APIs are out of scope beyond the documented sandbox
subset. The preview host is one local script that
copies the Rust framebuffer, forwards input, and performs browser fetches. It is
not a JavaScript desktop and does not run the kernel.
