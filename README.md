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
- A page renderer for HTML and CSS with **Taffy 0.16.1** layout: block, flex,
  grid, floats, tables, min/max sizes, and wrapped text. It paints every pixel
  in Rust.
- A browser with an address bar, Go, back, forward, reload, a loading state,
  and an **open in real browser** toolbar button. It fetches pages through a
  small host bridge.
- A **Boa 0.22** script sandbox in the WebAssembly build: `window`, `document`,
  timers, a selector subset, events on real clicks, and a loop/stack budget.
  A runaway script is stopped and logged in Monitor; it cannot freeze the
  desktop.
- An optional Rust fetch proxy in `tools/proxy/` for pages that do not send
  CORS headers. It removes scripts and cookies, rewrites links and images, and
  adds CORS. The preview works with or without it.
- PNG, JPEG, and BMP image decoding in pure Rust. CSS `url()` images use the
  same fetch path as `<img src>`.
- A local three-page site under `docs/preview/site/`. It uses one shared
  stylesheet, image fixtures, and a table. It needs no network.
- A WebAssembly preview where the host only copies the RGBA framebuffer to one
  canvas and forwards pointer and key events. All chrome and page content are
  Rust pixels.
- Documentation in this repository and inside the desktop Documents app.

There is no notice page inside the OS. A failed navigation shows an honest
error page with the reason, a **Retry** control, and an **Open in your browser**
action; the reason is also written to Monitor. Online pages load on GitHub Pages
without a local proxy: the host tries direct `fetch`, then public CORS relays,
and uses a configured local proxy first. YouTube is fetched and laid out like
any page; playback stays outside wsmOS and the toolbar can hand the address to
the host's real browser. The kernel does not link the script sandbox because it
has no `std`; its Browser keeps the built-in `aurora://` pages.

Read [docs/BROWSER.md](docs/BROWSER.md) for the renderer and fetch path.
Read [docs/NETWORK.md](docs/NETWORK.md) for the transport chain, limits, and
privacy costs.
Read [docs/ENGINE.md](docs/ENGINE.md) for Taffy, Boa, the sandbox budget, the
similarity measurements, and the WASM size.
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
the local site. Use the address field for a network page. Clicking or focusing
the field selects all text, so typing replaces the URL. A failed navigation
shows an error page with the reason, **Retry**, and **Open in your browser**,
and writes the reason to Monitor.

Online pages need no local proxy on the live preview. Each non-local request
goes through a transport chain: direct `fetch`, `proxy.cors.dev`, `cors.page`,
and AllOrigins, with a configured local proxy first. The chain has a 30 s total
budget, 10 s direct and 20 s relay timeouts, and a 6 MiB body limit. Add
`?relays=off` to disable public relays, or use the **Online relays** switch in
Settings. Details and privacy costs are in [docs/NETWORK.md](docs/NETWORK.md).

To use the fetch proxy as the first transport:

```sh
make proxy
./tools/proxy/target/release/wsm-fetch-proxy --port 8788
# open http://localhost:3000/preview/?proxy=http://127.0.0.1:8788
```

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

- The script sandbox runs inline scripts only. `<script src>` is not fetched,
  and there is no `fetch`, form submission, `Worker`, or web storage API.
- The sandbox has loop, recursion, stack, script-size, and DOM caps, but no
  per-script JavaScript heap quota. See [docs/ENGINE.md](docs/ENGINE.md).
- YouTube playback cannot work inside wsmOS. The official player needs DOM
  media, DRM, and protected stream URLs, and its terms forbid third-party
  players. The page content renders, and the toolbar's external-open button
  starts the host's real browser. No page shows a notice about the engine.
- PNG, JPEG, and BMP decode in pure Rust. A 5000 px image decodes, its layout
  box is capped at 4000 px, and the page scrolls. Images above the decoder
  limits show the alt placeholder instead of failing the page.
- Cross-origin pages work through the public relays. A CORS, TLS, DNS,
  offline, or HTTP failure shows an error page with the reason and logs every
  transport attempt in Monitor. Public relays can see the URLs you load; a
  local proxy stays first when you configure it.
- The proxy is a local development tool. It is not an anonymity service, it
  has no login state, and it must not be exposed to the internet. DNS
  rebinding remains a documented residual risk.
- The kernel has no NIC, no TLS, no mouse driver, and no persistent disk.
- The VFS is in memory. The browser host saves a snapshot in `localStorage`.
- The kernel is a single-privilege ring-0 prototype. It has no process
  isolation and no UEFI or SMP boot.
- The font atlas has one weight and covers ASCII 32-126. Accented letters
  outside that range get a blank half-width advance. CSS `font-weight` is
  parsed, but bold text may look the same as normal text.

## Tests

| Command | What it checks |
| --- | --- |
| `make verify` | Format, Clippy, the host tests, repository and documentation checks, the proxy, the WASM ABI, the ISO, and both QEMU boot paths |
| `make proxy-test` | Builds and tests the Rust fetch proxy, including hostile URLs and size caps |
| `make wasm` | Builds the Rust module and runs 61 Wasmtime ABI checks |
| `make preview` | Rebuilds the preview module and runs the same 61 checks against the committed copy |
| `make preview-browser` | Builds the proxy, then runs 154 Chromium app/hostile checks, 58 transport-chain checks (42 stub + 16 live), 15 proxied-page checks, and 36 engine checks. It needs Playwright and Chromium |
| `make engine-browser` | Runs only the Taffy and Boa fixture gate, including the real Wikipedia article through the proxy |
| `python3 os/scripts/qemu-test.py --app-screenshots docs/images/kernel-pages` | Boots the kernel and runs 67 checks, including five app-page captures |

The Chromium app suite opens every app, uses its main action, resizes, moves,
and closes its window, and covers keyboard, focus loss, empty and 4 KB fields,
control characters, invalid UTF-8, a 2 KB URL, a 20-step link chain, a
200-row table, a 5000 px image, rapid clicks, outside clicks, and a drag past
the edge. It reports peak heap, peak WASM memory, and the slowest frame, and
fails above 33 ms at 1x CPU. The transport suite stubs every chain order,
timeout, budget, size, gzip, and all-fail case, then loads example.com, Hacker
News, Debian, and the Wikipedia Rust article through the live chain. The proxy
suite loads a proxied local page and YouTube's real page or a network error. The
engine suite loads 13 fixtures, checks real clicks and timers, stops a runaway
loop, and renders 4000 nodes and 300 links. See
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
os/tests/transport_browser.py Chromium transport chain, error page, and live page test
os/tests/engine_browser.py   Taffy and script fixture gate in Chromium
os/tests/layout_similarity.py Chromium-vs-OS pixel comparison and diff images
```

Generated files under `os/target/` and `os/dist/` are ignored by Git. The only
committed WebAssembly file is `docs/preview/aurora.wasm`, the preview module.
The dev profile keeps line-table debug info and disables incremental caches,
so `os/target/` stays small. `make clean` removes the target and dist output.
Read [the merge record](docs/MERGE.md), [the audit](docs/AUDIT.md), and
[the reference review](docs/REFERENCE_REVIEW.md) for provenance.

## License

The top-level license is GPL-3.0. The selected Rust seed's README and Cargo
manifests declared MIT; the crate metadata keeps that notice. See
[the reference review](docs/REFERENCE_REVIEW.md) for the archive provenance and
the license caveat.


## Native Rust UI (2026-12)

Every app except the Browser document view now paints a native Rust interface
from `ui.rs` and `native_apps.rs`: grouped Settings cards, Monitor graphs,
Files sidebar and preview, Editor preview toggle, Docs markdown pages, and
vector icons across chrome. See [docs/UI.md](docs/UI.md) and the before/after
screenshots in `docs/images/ui/`.
