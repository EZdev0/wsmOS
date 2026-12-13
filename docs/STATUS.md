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
- Honest JavaScript handling:
  - YouTube is blocked before fetch with a clear reason.
  - Pages with a `<noscript>` gate, app-root marker, or very little text plus
    scripts show the blocked page.
  - **Open in your browser** uses a host bridge call during the real input
    event. **Try again** reloads.
  - No video is faked. YouTube playback is not possible with this stack.
- A larger Chromium gate:
  - Every app opens, uses its main action, resizes, moves, and closes.
  - Keyboard shortcuts, typing, Escape, Tab, arrows, and focus loss.
  - Hostile input: empty and 4 KB fields, control characters, invalid UTF-8, a
    2 KB URL, a 20-step chain, a huge page, a 200-row table, a 5000 px image,
    rapid clicks, outside clicks, and a drag past the edge.
  - Peak heap, peak WASM memory, and slowest frame are reported. A frame above
    33 ms at 1x CPU fails the run.
- New proof images at 1024x768 and 412x915: a real proxied Debian page, the
  YouTube blocked page with both actions, the PNG image page, and the proxy
  status page.

## Test state

| Layer | Status |
| --- | --- |
| Host unit and integration tests | 181 passed under `make test` (162 unit + 19 integration) |
| Wasmtime ABI checks | 53 passed under `make wasm` |
| Chromium app and hostile suite | 146 checks passed |
| Chromium proxy and real-page suite | 16 checks passed |
| QEMU kernel checks | 67 passed with `--app-screenshots` |
| Rust fetch proxy tests | 13 unit + 10 integration passed |
| Repository and documentation checks | Green |

The slowest frame in the final app run was 22.0 ms; the 33 ms guard passed. The
frame and memory numbers come from the host stats in the same run, not from an
estimate. The run warms one app once and does not count Playwright screenshots
(which start a second renderer) in the frame window.

## Known limits

- No JavaScript inside pages. Scripts are stripped. Pages that need scripts
  show the blocked page or a partial server-rendered view.
- No forms, media, web fonts, or CSS `@import`.
- YouTube cannot play video inside wsmOS. The open-in-browser action is the
  supported path.
- The fetch proxy is a local development tool. No login state, no anonymity,
  no internet exposure, and a documented DNS-rebinding risk.
- Cross-origin direct fetches still need CORS when the proxy is not used.
- The kernel has no NIC, no TLS, no mouse driver, and no persistent disk.
- The font atlas has one weight. Parsed bold text may not look heavier.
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
use the same fetch model as the preview. JavaScript execution, forms, and media
stay out of scope.

## Out of scope

JavaScript execution, forms, media playback, DRM, and general-purpose browser
compatibility are out of scope. The preview host is one local script that
copies the Rust framebuffer, forwards input, and performs browser fetches. It is
not a JavaScript desktop and does not run the kernel.
