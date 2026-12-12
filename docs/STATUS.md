# Current status

**Milestone 0.3 - browser, motion, and documentation.** Updated 12 December
2026.

The repository builds a Rust x86_64 kernel, a GRUB BIOS ISO, and a Rust
WebAssembly C-ABI module. QEMU boots the direct Multiboot ELF, the real
`grub-mkrescue` ISO, and the forced `grub-mkimage` + `xorriso` fallback. The
shared core runs the desktop, the browser fetch path, and the animation clock.

- Repository: <https://github.com/EZdev0/wsmOS>
- Preview: <https://ezdev0.github.io/wsmOS/preview/>
- CI: [`.github/workflows/ci.yml`](../.github/workflows/ci.yml)
- Testing: [testing matrix](TESTING.md)
- Browser: [browser notes](BROWSER.md)
- Animations: [animation notes](ANIMATIONS.md)
- Boot instructions: [booting](BOOTING.md)
- Merge evidence: [merge record](MERGE.md), [audit](AUDIT.md)
- CI evidence: [CI record](CI.md)
- Fixed incidents: [error ledger](ERRORS_AND_FIXES.md)

## Build and run

```sh
make verify          # format, Clippy, tests, docs, WASM, ISO, QEMU
make preview         # build the preview module and run the Wasmtime checks
make preview-browser # drive the host in Chromium (needs Playwright)
make qemu-test       # direct ELF boot
make qemu-iso        # GRUB ISO boot
```

## What this milestone adds

- A working Browser app in the shared Rust desktop:
  - Address field, **Go**, back, forward, reload, loading bar, and error page.
  - Page history and keyboard control.
  - A host fetch bridge in `docs/preview/host.js`.
  - Script stripping. HTML, CSS, links, lists, tables, and BMP images remain.
  - Real CORS, TLS, offline, and HTTP failure reporting. The window never goes
    blank.
- A local three-page site at `docs/preview/site/`:
  - `index.html`, `page-two.html`, and `page-three.html`.
  - One shared `style.css`.
  - Two BMP images and a table.
  - Linked from the browser start page. No network is needed.
- Styled page output:
  - External stylesheets, inline style, class, ID, and descendant selectors.
  - Colours, backgrounds, borders, radius, padding, margins, font size and
    weight, line height, alignment, bullets, table cell padding, link hover,
    and scaled images.
  - 28/22/17 px heading steps and readable line length on the local site.
- Complete desktop motion:
  - Boot fade, window open, close, minimise, maximise, and focus raise.
  - Dock hover lift with a tooltip and running-app dots.
  - Launcher open and close with dim and a real backdrop blur.
  - Toast slide and fade.
  - Terminal and browser caret blink.
  - One quadratic ease-out curve and time-based progress.
  - Reduced motion disables every item.
- Documentation:
  - [README](../README.md) with browser and kernel run paths.
  - [Browser notes](BROWSER.md) with the fetch ABI and limits.
  - [Animation notes](ANIMATIONS.md) with durations and easing.
  - This status page, the [testing matrix](TESTING.md), and the
    [roadmap](ROADMAP.md).
  - The in-OS Documents app shows the same pages with working navigation.

## Test state

| Layer | Status |
| --- | --- |
| Host unit and integration tests | Green under `make verify` |
| Wasmtime ABI checks | 49 passed under `make wasm` |
| Chromium host test | Green under `make preview-browser` when Playwright is installed |
| QEMU kernel checks | 67 passed with `--app-screenshots` |
| Repository and documentation checks | Green |

The Chromium test covers the browser start page, local site navigation, the
error page, window and launcher motion, reduced motion, frame times, and
5-frame strips. The Wasmtime test covers the fetch request, CSS and image
delivery, the settled page, and the error state. The QEMU test keeps the kernel
paths green.

## Known limits

- No JavaScript inside pages. Scripts are stripped.
- No forms, media, or web fonts.
- BMP images only. PNG and JPEG are not decoded.
- The browser fetches `<img src>` images, including remote URLs. CSS `url()`
  images are not fetched.
- Cross-origin pages need CORS headers. The host reports a general
  `Failed to fetch` when the browser blocks a request.
- The kernel has no NIC, no TLS, no mouse driver, and no persistent disk.
- The font atlas has one weight. Parsed bold text may not look heavier.
- The kernel is a single-privilege ring-0 prototype. It has no process
  isolation and no UEFI or SMP boot.

## Preview hosting

GitHub Pages serves the site from `main` + `/docs`. The live pages are
<https://ezdev0.github.io/wsmOS/> and
<https://ezdev0.github.io/wsmOS/preview/>. The site entry is
`docs/index.html`; the preview entry is `docs/preview/index.html`. If the
repository becomes private, Pages stops unless the plan includes private
Pages.

## Next milestone

Add a VirtIO network driver and a minimal TLS path to the kernel. Then the
kernel Browser can use the same fetch model as the preview. Before that, add a
kernel mouse driver and a persistent filesystem. Add PNG and JPEG decoding and
CSS `url()` image fetching to the renderer.

## Out of scope

JavaScript execution, forms, media playback, and general-purpose browser
compatibility are out of scope. The preview host is one local script that
copies the Rust framebuffer, forwards input, and performs browser fetches. It is
not a JavaScript desktop and does not run the kernel.
