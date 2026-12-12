# Testing and continuous integration

The checks are layered. Shared algorithms, the real WebAssembly ABI, the
Chromium host path, and the bare-metal boot paths each have their own evidence.
Run every command from the repository root.

## Local commands

| Command | Coverage | Requirements |
| --- | --- | --- |
| `make verify` | The complete local gate: repository and documentation checks, `rustfmt`, Clippy, host unit and integration tests, WASM smoke, primary image, both boot paths, the ISO guard, and the forced fallback | All requirements below |
| `python3 scripts/check_repo.py` | Required docs, Markdown links, TOML, YAML, workflow pins, bash and Python syntax, the JavaScript source ban, and the preview-host boundary | Python 3.11+, PyYAML, bash |
| `make fmt-check` | Whole-workspace `rustfmt --check` | Rust stable with rustfmt |
| `cargo test --manifest-path os/Cargo.toml -p aurora` | Host unit and integration tests: URL, HTTP, HTML, CSS, layout, images, browser history, desktop session, window manager, launcher, themes, VFS, shell, animations, and reduced motion | Rust stable |
| `make clippy` | Shared core, WASM target, and kernel target with `-D warnings` | Rust targets installed |
| `make wasm` | Builds the Rust module and runs 49 Wasmtime ABI checks, including the browser fetch path | Rust WASM target, Python Wasmtime |
| `make preview` | Rebuilds the module, copies it to `docs/preview/aurora.wasm`, and runs the same 49 checks against the committed copy | Rust WASM target, Python Wasmtime |
| `make preview-browser` | Starts a local server and drives the real `host.js` in Chromium. Covers the browser toolbar, the local site, page navigation, the error page, animations, reduced motion, frame times, and screenshot/strip mode | Playwright and Chromium |
| `make kernel` | Builds the freestanding kernel ELF image | Rust kernel target, `objcopy` |
| `make tools` | Extracts GRUB, xorriso, and QEMU under the ignored `os/.tools/` prefix when the host has no root access | Python 3.11+, network, `dpkg-deb` |
| `make image` | Builds the GRUB BIOS ISO. It checks the El Torito boot record and rejects a data-only image | Kernel tools, GRUB tools, `xorriso` |
| `./os/scripts/build-iso.sh --check-iso PATH` | Validates an existing ISO | `xorriso` |
| `./os/scripts/test-iso-guard.sh` | Creates a data-only ISO and asserts that the guard rejects it | `xorriso` |
| `make qemu-test` | Direct Multiboot boot, COM1 shell, scheduler, VFS, keyboard, window manager, launcher, themes, and framebuffer output (48 checks) | Kernel image, QEMU |
| `python3 os/scripts/qemu-test.py --app-screenshots docs/images/kernel-pages` | The full kernel path plus five app-page captures (67 checks) | Kernel image, QEMU |
| `make qemu-iso` | The same boot checks with the generated GRUB ISO | ISO, QEMU |

## One-command gate

```sh
make verify
```

This is the single local command for the full check. It requires the real
`grub-mkrescue` path for the primary image, boots the direct ELF and the ISO,
rejects a data-only ISO, boots the forced `grub-mkimage` + `xorriso` fallback,
and rebuilds the primary image at the end.

The gate prints its own counts. Treat the printed result as the source of
truth for the host suites. The fixed counts in this document are the 49
Wasmtime checks and the 67 kernel checks with app screenshots.

## What is asserted

### Host tests

The host suite covers:

- URL resolution and HTTP request and response parsing.
- Malformed and hostile HTML and CSS.
- Stylesheet collection, class, ID, and descendant selectors, `:hover`, tables,
  lists, and inline style.
- BMP decoding, image scaling, and missing-image placeholders.
- Browser history, relative links, the address bar, loading state, error state,
  and resource queue.
- The desktop session: icons, window drag and resize, focus, terminal input,
  editor save, theme changes, launcher filtering, and status JSON.
- The window manager: open, focus, close, minimise, maximise, restore, move,
  resize, clamp, and cycle.
- Animations: the ease-out function, window opening rect, launcher opening and
  closing, ghost lifetime, toast timeline, focus raise, and the reduced-motion
  path.
- VFS operations, snapshots, shell commands, terminal bounds, and scheduler
  accounting.

### Wasmtime ABI checks

`make wasm` calls the real compiled module. It does not use a mock or a
hand-written WAT file. The 49 checks cover:

- Version, shell, VFS, URL, HTTP, browser layout, pixel render, link hit test,
  and browser history.
- Desktop initialization, boot entry, icon tap, terminal typing, shell
  commands, theme change, focus loss, resize at 400 and 1400 px, and VFS
  restore into the Editor.
- Browser fetch:
  - `desktop_browser_open` asks the host for `site/index.html`.
  - The test delivers HTML with an external stylesheet and an image.
  - The test confirms both resource requests.
  - The test delivers CSS and a BMP.
  - The status reports an idle page with one stylesheet and one image.
  - A failed delivery reports the error state and the reason.

`make preview` runs the same suite against `docs/preview/aurora.wasm`. A stale
committed module therefore fails.

### Chromium host test

`python3 os/tests/preview_browser.py` executes the real `host.js` in Chromium
against a local static server. It checks:

- Boot readiness, `Enter`, the desktop, the seven icons, and the launcher
  shortcut before the first pointer click.
- Terminal input and shell output, theme change, focus loss, Editor save, and
  the VFS snapshot across a reload.
- A real touch tap and a CDP title drag at phone width.
- The Browser app:
  - The start page and address bar.
  - The local site loaded by a link click.
  - The external stylesheet and the BMP image.
  - A link click from page one to page two.
  - A blocked fetch that shows the error page with Retry.
- Animations:
  - Rust frame cost during window open, window drag, launcher open, and minimise.
  - p95 and max frame cost, with a p95 target under 16.7 ms.
  - Two 5-frame strips: one window opening and one launcher opening.
  - Reduced motion: no boot slide, window motion, or launcher motion, and the
    animation flag stays idle. Unit tests cover ghosts, toasts, and carets.
- No third-party request and no page error.

Install the browser once:

```sh
python3 -m pip install -r tools/requirements-browser.txt
python3 -m playwright install --with-deps chromium
make preview
make preview-browser
```

`make verify` does not install a browser. The Chromium layer stays a separate
target.

To write the screenshots and strips:

```sh
python3 os/tests/preview_browser.py --screenshots docs/images/browser
```

The suite writes captures at 1024x768 and 412x915 for the browser start page,
local site page one and page two, the error page, and the launcher. It writes
the two 5-frame strips at 1024x768.

### QEMU checks

The QEMU harness reads the real serial console and framebuffer. It checks:

- Timer ticks and both worker counters advance.
- The in-memory VFS survives shell commands.
- PS/2 keyboard events reach the kernel.
- `calc 42` changes the terminal output and pixels.
- `Alt+Tab`, `Ctrl+K`, `Ctrl+T`, `Ctrl+M`, and `Ctrl+W` work.
- The launcher filters `files` to the first result.
- The window manager opens every app and reports windows and focus.
- Terminal overflow: auto-follow, `Page Up` pause, `Home`, and `End` resume.
- Shell commands `tree /etc`, `stat /etc/hostname`, `theme`, `bookmark`, and
  `bookmarks`.

The default suite has 48 checks. The app-screenshot mode adds 19 checks and
reports 67.

## Kernel app-page evidence

This command boots the kernel, opens five shared pages, and writes two PNGs per
app. The full frame is 1024x768 QEMU output. The page crop is 779x454, taken
from the kernel's logged `[ui] content=WxH+X+Y` rectangle.

```sh
python3 os/scripts/qemu-test.py --app-screenshots docs/images/kernel-pages
```

| Full screen | Page crop | Page | Cream paper | Brightness |
| --- | --- | --- | --- | --- |
| [`overview.png`](images/kernel-pages/overview.png) | [`overview-page.png`](images/kernel-pages/overview-page.png) | Overview | 0.938 | 235.3 |
| [`browser.png`](images/kernel-pages/browser.png) | [`browser-page.png`](images/kernel-pages/browser-page.png) | Browser | 0.952 | 235.1 |
| [`editor.png`](images/kernel-pages/editor.png) | [`editor-page.png`](images/kernel-pages/editor-page.png) | Editor | 0.988 | 244.4 |
| [`settings.png`](images/kernel-pages/settings.png) | [`settings-page.png`](images/kernel-pages/settings-page.png) | Settings | 0.986 | 244.2 |
| [`calculator.png`](images/kernel-pages/calculator.png) | [`calculator-page.png`](images/kernel-pages/calculator-page.png) | Calculator | 0.991 | 244.8 |

Cream paper counts both page tones: body `#f6f7f4` and the card/table tint
`#eef0e8`. The same run checks that each page crop differs from the previous
one, so a stale frame cannot pass.

The kernel Editor, Settings, and Calculator pages are short. The kernel defers
those apps to the terminal. Their surface matches the shared document look;
their content is not the full browser desktop app.

## QEMU screen-session evidence

This command boots the real GRUB ISO, writes the ordered frames from one run,
and runs the ISO suite:

```sh
python3 os/scripts/qemu-test.py --iso --session-dir docs/images/boot-session
```

| File | What the frame shows |
| --- | --- |
| `images/boot-session/boot-01.png` | SeaBIOS reports `Booting from DVD/CD...` |
| `images/boot-session/boot-02.png` | First desktop frame after boot |
| `images/boot-session/terminal-command.png` | Terminal after `calc 42`; output `42` |
| `images/boot-session/terminal-overflow.png` | Terminal after three `help` runs |
| `images/boot-session/workspace-files.png` | Files window with the in-memory VFS |
| `images/boot-session/workspace-monitor.png` | Monitor window with live counters |
| `images/boot-session/workspace-render-lab.png` | Render Lab with the Rust layout |
| `images/boot-session/desktop-windows.png` | Five cascaded windows |
| `images/boot-session/focus-terminal.png` | `Alt+Tab` moved focus to Terminal |
| `images/boot-session/launcher.png` | `Ctrl+K` launcher |
| `images/boot-session/launcher-filter.png` | Launcher filtered by `files` |
| `images/boot-session/theme-cyan.png` | `Ctrl+T` switched the accent to cyan |

The frames prove the screen output of this QEMU run. They do not prove input
latency, physical hardware output, or a different QEMU or VGA implementation.
The serial assertions in the same run cover the state changes.

## Terminal overflow evidence

![Terminal follows the newest output](images/terminal-follow.png)

*Auto-follow keeps the newest command output visible.*

![Terminal paused with older output](images/terminal-paused.png)

*`Page Up` pauses follow and moves into older scrollback.*

![Terminal resumed at the bottom](images/terminal-resumed.png)

*`End` resumes follow. Typing also resumes it.*

```sh
python3 os/scripts/qemu-test.py --evidence-dir docs/images
```

## CI workflow

`.github/workflows/ci.yml` has two jobs.

**Repository, Rust, and WebAssembly verification** runs the repository checks
(including Python and bash syntax and the preview boundary), `rustfmt
--check`, host tests, target-aware Clippy with `-D warnings`, the WebAssembly
build, 49 Wasmtime checks, the committed preview module's ABI checks, and the
WASM artifact upload.

**QEMU boot verification** installs GRUB and QEMU, builds the images, boots both
primary paths, rejects a data-only ISO, and builds and boots the forced
`grub-mkimage` + `xorriso` fallback. The `.iso` and `.elf` artifacts are
uploaded only after both jobs succeed.

GitHub Pages serves `docs/` from `main`, including the preview. The Chromium
test runs in a browser-capable local environment or job; it needs Playwright.

## Reporting results honestly

A source checkout alone does not prove a kernel boots. Record the exact
command, target, QEMU version, and serial log when you report a hardware or
QEMU result. If Rust, Wasmtime, GRUB, Playwright, or QEMU is unavailable, say
which layer did not run. Do not replace a test with a generated success
message.
