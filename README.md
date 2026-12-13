# wsmOS Aurora

**Repository:** <https://github.com/EZdev0/wsmOS>

wsmOS is a small desktop operating system written in Rust. One shared core
runs on two targets: an x86_64 kernel and a WebAssembly module. The core owns the window manager, compositor, themes, VFS, shell, and an HTML/CSS document
renderer. The browser shows real pages through an optional local fetch proxy,
and the desktop animates from a millisecond clock.

> **Scope, honestly:** wsmOS is an early hobby system, not a secure
> general-purpose OS. It has one privilege level, an in-memory VFS, and no
> kernel network stack. See [Current limits](#current-limits) and the
> [roadmap](docs/ROADMAP.md).

![Aurora desktop after a GRUB ISO boot in QEMU](docs/images/boot-session/boot-02.png)

## What wsmOS is

- A Rust `no_std + alloc` core. The same modules serve the kernel and the
  WebAssembly build.
- A software desktop: boot screen, glass top bar, dock, launcher, ten apps,
  and a floating window manager with open, focus, close, minimise, maximise,
  move, resize, and cycle.
- A page renderer for HTML and CSS. It parses the document, applies styles,
  lays out blocks, lists, tables, links, and images, and paints every pixel in
  Rust.
- A browser with an address bar, Go, back, forward, reload, a loading state,
  and an error page with Retry. It fetches pages through a small host bridge.
- An optional Rust fetch proxy in `tools/proxy/` for pages that do not send
  CORS headers. It removes scripts and cookies, rewrites links and images, and
  adds CORS. The preview works with or without it.
- PNG, JPEG, and BMP image decoding in pure Rust. CSS `url()` images use the
  same fetch path as `<img src>`.
- An honest blocked page for YouTube and JavaScript-only pages. It names the
  reason and offers **Open in your browser** and **Try again**. It never shows
  a blank window and never fakes video playback.
- A local three-page site under `docs/preview/site/`. It uses one shared
  stylesheet, image fixtures, and a table. It needs no network.
- A WebAssembly preview where the host only copies the RGBA framebuffer to one
  canvas and forwards pointer and key events. All chrome and page content are
  Rust pixels.
- Documentation in this repository and inside the desktop Documents app.

No JavaScript runs inside a page. Scripts are removed before the parser sees
the document. The only JavaScript in the repository is `docs/preview/host.js`.
It copies pixels, forwards input, fetches URLs for the browser bridge, and
stores the VFS and theme in `localStorage`.

Read [docs/BROWSER.md](docs/BROWSER.md) for the renderer and fetch path.
Read [docs/ANIMATIONS.md](docs/ANIMATIONS.md) for every duration and easing.

## Run in the browser

Requirements: stable Rust with the `wasm32-unknown-unknown` target, and Python
3.11+ with Wasmtime installed.

```sh
rustup target add wasm32-unknown-unknown
python3 -m pip install -r tools/requirements.txt

make preview
python3 -m http.server 3000 --directory docs
```

Open <http://localhost:3000/preview/>. Press `Enter` or click once to leave the
boot screen. Click a desktop icon, a dock slot, or use `Ctrl+K` for the
launcher.

The Browser app opens on `aurora://start`. Select **Tideglass Studio** to load
the local site. Use the address field for a network page. A failed fetch shows
the error page with the reason and a Retry action.

To load real pages that do not send CORS headers, start the fetch proxy and
open the preview with its address:

```sh
make proxy
./tools/proxy/target/release/wsm-fetch-proxy --port 8788
# open http://localhost:3000/preview/?proxy=http://127.0.0.1:8788
```

Without the query the preview uses direct `fetch` and keeps the offline site.
Read [the proxy notes](tools/proxy/README.md) and its
[security limits](tools/proxy/SECURITY.md).

`make preview` builds `docs/preview/aurora.wasm` and runs the Wasmtime smoke
test. GitHub Pages publishes the same preview from `main` + `/docs` at
<https://ezdev0.github.io/wsmOS/preview/>.

## Run on bare metal or QEMU

```sh
./os/scripts/build-kernel.sh
python3 os/scripts/qemu-test.py
```

The kernel test writes 67 checks when you add app screenshots:

```sh
python3 os/scripts/qemu-test.py --app-screenshots docs/images/kernel-pages
```

The QEMU binary is under `os/.tools/root/usr/bin/qemu-system-x86_64` in this
workshop image. See [docs/BOOTING.md](docs/BOOTING.md) for ISO and GRUB
details.

The kernel Browser keeps the built-in `aurora://` pages. The kernel has no NIC
and no TLS stack, so it cannot fetch a network page. The page renderer, window
manager, and compositor are the same code as the browser build.

## Keyboard shortcuts

These shortcuts work in the browser desktop:

| Key | Action |
| --- | --- |
| `Enter` | Leave the boot screen |
| `Ctrl+K` | Open or close the launcher. Type to filter, `Enter` opens the first match |
| `Ctrl+T` | Open the Terminal |
| `Ctrl+W` | Close the focused window |
| `Ctrl+M` | Minimise the focused window |
| `Ctrl+Space` | Maximise or restore the focused window |
| `Alt+Tab` | Cycle the focused window |
| `Ctrl+S` | Save the Editor file and show a toast |
| `Ctrl+L` | Focus the browser address field |
| `Ctrl+R` | Reload the browser page |
| `Enter` | Load the address while the field has focus |
| `Escape` | Leave the address field or drop window focus |
| Arrows, `Page Up`, `Page Down`, `Home`, `End` | Scroll the focused page; the mouse wheel also scrolls |
| `1` to `6` | Open an app in the kernel, in dock order |

The kernel uses its own number-row map. `Ctrl+T` cycles the theme accent in the
kernel and opens the Terminal in the browser preview.

## Current limits

- JavaScript, forms, media elements, and web fonts are not supported. The
  renderer removes scripts and does not execute them. A page whose visible
  content depends on scripts shows the blocked page, not a blank frame.
- YouTube playback cannot work inside wsmOS. The official player needs
  JavaScript, DOM media, and protected stream URLs. The blocked page offers
  **Open in your browser**, which opens the URL outside wsmOS.
- PNG, JPEG, and BMP decode in pure Rust. A 5000 px image decodes, its layout
  box is capped at 4000 px, and the page scrolls. Images above the decoder
  limits show the alt placeholder instead of failing the page.
- Cross-origin pages need CORS headers unless the fetch proxy is used. A CORS,
  TLS, DNS, offline, or HTTP failure shows the error page with the reason. It
  never shows a blank window.
- The proxy is a local development tool. It is not an anonymity service, it
  has no login state, and it must not be exposed to the internet. DNS
  rebinding remains a documented residual risk.
- The kernel has no NIC, no TLS, no mouse driver, and no persistent disk.
- The VFS is in memory. The browser host saves a snapshot in `localStorage`.
- The kernel is a single-privilege ring-0 prototype. It has no process
  isolation and no UEFI or SMP boot.
- The font atlas has one weight. CSS `font-weight` is parsed, but bold text
  may look the same as normal text.

## Tests

| Command | What it checks |
| --- | --- |
| `make verify` | Format, Clippy, 181 host tests, repository and documentation checks, the proxy, the WASM ABI, the ISO, and both QEMU boot paths |
| `make proxy-test` | Builds and tests the Rust fetch proxy, including hostile URLs and size caps |
| `make wasm` | Builds the Rust module and runs 53 Wasmtime ABI checks |
| `make preview` | Rebuilds the preview module and runs the same 53 checks against the committed copy |
| `make preview-browser` | Builds the proxy, then runs 146 Chromium app/hostile checks and 16 proxied-page checks. It needs Playwright and Chromium |
| `python3 os/scripts/qemu-test.py --app-screenshots docs/images/kernel-pages` | Boots the kernel and runs 67 checks, including five app-page captures |

The Chromium app suite opens every app, uses its main action, resizes, moves,
and closes its window, and covers keyboard, focus loss, empty and 4 KB fields,
control characters, invalid UTF-8, a 2 KB URL, a 20-step link chain, a
200-row table, a 5000 px image, rapid clicks, outside clicks, and a drag past
the edge. It reports peak heap, peak WASM memory, and the slowest frame, and
fails above 33 ms at 1x CPU. The proxy suite loads Debian, Wikipedia, a proxied
local page, CSS images, YouTube's blocked page, and the host bridge. See
[docs/TESTING.md](docs/TESTING.md) for the full matrix and the proof images.

## Repository map

```text
AGENTS.md                    Contribution and agent rules
.github/workflows/ci.yml     Verification and QEMU boot jobs
scripts/check_repo.py        Repo, docs, TOML, workflow, syntax, and language checks
docs/                        Browser, animation, architecture, boot, testing, status, and CI docs
docs/preview/                WebAssembly preview: HTML, host.js, aurora.wasm, local site
docs/preview/site/           Local pages, style.css, BMP/PNG/JPEG fixtures, chain pages
tools/proxy/                 Rust fetch proxy, tests, security notes
docs/index.html              Static project landing page for GitHub Pages
os/crates/aurora/            no_std core, browser engine, desktop, WM, VFS, shell
os/crates/aurora-kernel/     x86_64 kernel, hardware, framebuffer UI
os/crates/aurora-wasm/       Rust-only WebAssembly C ABI
os/scripts/                  Kernel, WASM, ISO builders and QEMU harness
os/tests/wasm_smoke.py       Executes the real WASM ABI with Wasmtime
os/tests/preview_browser.py  Chromium app, keyboard, and hostile-input test
os/tests/proxy_browser.py    Chromium real-page and proxy test
```

Generated files under `os/target/` and `os/dist/` are ignored by Git. The only
committed WebAssembly file is `docs/preview/aurora.wasm`, the preview module.
Read [the merge record](docs/MERGE.md), [the audit](docs/AUDIT.md), and
[the reference review](docs/REFERENCE_REVIEW.md) for provenance.

## License

The top-level license is GPL-3.0. The selected Rust seed's README and Cargo
manifests declared MIT; the crate metadata keeps that notice. See
[the reference review](docs/REFERENCE_REVIEW.md) for the archive provenance and
the license caveat.
