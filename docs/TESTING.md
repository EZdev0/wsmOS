# Testing and continuous integration

The checks are layered so shared algorithms, the real WebAssembly ABI, and the bare-metal boot paths have separate evidence. Run them from the repository root.

## Local commands

| Command | Coverage | Requirements |
| --- | --- | --- |
| `make verify` | The complete local gate with the same layers as CI: repository check, `rustfmt`, Clippy, unit/integration tests, WASM smoke, primary image, both boot paths, the ISO guard, and the forced fallback | All requirements below |
| `python scripts/check_repo.py` | Required docs, Markdown links, TOML, duplicate-free YAML, workflow structure and action pins, bash/Python syntax, the JavaScript/TypeScript source ban, and the preview-host boundary | Python 3.11+, PyYAML, bash |
| `make fmt-check` | Whole-workspace `rustfmt --check` | Rust stable with rustfmt |
| `cargo test --manifest-path os/Cargo.toml -p aurora` | `no_std` core unit tests, window manager, launcher ranking, themes, terminal model, shell commands, and HTML/CSS/layout/raster integration tests | Rust stable |
| `make clippy` | Shared core, WASM target, and kernel target with `-D warnings` | Rust targets installed |
| `make wasm` | Compiles the Rust module and runs the C ABI smoke suite against the actual `.wasm` | Rust WASM target, Python Wasmtime |
| `make preview` | Rebuilds the module, copies it to `docs/preview/aurora.wasm`, and runs the 38-check ABI suite against that committed copy | Rust WASM target, Python Wasmtime |
| `make preview-browser` | Starts a local server and drives `host.js` in Chromium: first-load `Ctrl+K`, icon click, terminal typing, theme, wallpaper blur, reload, touch drag, and the no-third-party-request check (17 checks). CI runs it; `make verify` does not install a browser | Playwright and Chromium |
| `make kernel` | Builds the freestanding kernel ELF image | Rust kernel target, `objcopy` |
| `make tools` | Extracts GRUB, xorriso, and QEMU under the ignored `os/.tools/` prefix when the host has no root access; exits immediately when the host tools exist | Python 3.11+, network, `dpkg-deb` |
| `make image` | Builds the GRUB BIOS ISO with `grub-mkrescue -d`, falls back to `grub-mkimage` + `xorriso` when needed, checks the Multiboot image when `grub-file` is present, and rejects an ISO without a full-line El Torito boot record | Kernel tools, GRUB tools, and `xorriso` |
| `./os/scripts/build-iso.sh --check-iso PATH` | Validates an existing ISO and exits non-zero for a missing or data-only image | `xorriso` |
| `./os/scripts/test-iso-guard.sh` | Creates a data-only ISO and asserts that `--check-iso` rejects it | `xorriso` |
| `make qemu-test` | Direct Multiboot boot, COM1 shell, scheduler progress, VFS operations, keyboard IRQ, window manager, launcher, themes, and framebuffer output | Kernel image, QEMU |
| `make qemu-iso` | The same 48 smoke checks, booting the generated GRUB ISO | ISO, QEMU |

## One-command gate

```sh
make verify
```

This is the single local command for the full check. It requires the real
`grub-mkrescue` path for the primary image, boots the direct ELF and the ISO,
rejects a data-only ISO, boots the forced `grub-mkimage` + `xorriso` fallback,
and rebuilds the primary image at the end.

Real output from 11 December 2026 (exit status 0):

```text
Repository checks passed: 12 Markdown files, 5 TOML files, 1 YAML workflow/config files, 6 shell scripts, 5 Python files, 1 JavaScript/TypeScript files.
test result: ok. 120 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
38 Wasmtime smoke checks passed
Built .../aurora-kernel.elf (396468 bytes)
ISO check: El Torito boot record present
Built .../aurora.iso (3098624 bytes); GRUB path: grub-mkrescue
48 QEMU boot tests passed (ELF)
48 QEMU boot tests passed (ISO)
ISO guard rejected the data-only image
Built .../aurora.iso (927744 bytes); GRUB path: grub-mkimage+xorriso
48 QEMU boot tests passed (ISO)
Built .../aurora.iso (3098624 bytes); GRUB path: grub-mkrescue
verify: all local gates passed
```

The command does not cover physical hardware, mouse input, a network stack,
persistent kernel storage, UEFI, SMP, or performance. It runs in QEMU only and
does not measure code coverage.

## What is asserted

- **Core tests** cover URL resolution, HTTP parsing, malformed/hostile HTML and CSS, style/layout behavior, framebuffer clipping and color conversion, desktop viewport/composition, keyboard decoding (shift, caps lock, releases, arrows, function keys, Ctrl/Alt/Tab), the window manager (open/focus/close/minimize/maximize/move/resize/clamp/cycle), app identity round-trips (digit, F-key, scancode, title, address, and dock label agree for every app), launcher ranking (including `files` above Terminal), themes (accent, wallpaper, motion, `set`), terminal scrollback/input bounds/history recall/line kill/marker translation/HTML escaping, VFS operations/snapshots, shell completion/`tree`/`stat`/`storage`/`bookmark`/`theme`, and scheduler accounting.
- **Wasmtime smoke tests** call exported version, shell, VFS, URL, HTTP, browser-layout, pixel-render, link-hit-test, and history functions. They also drive the desktop ABI exactly as the browser host does: initialize a session, copy a full RGBA frame, tap an app icon, type into the focused terminal, run the shell, change the theme, drop focus on the wallpaper, resize to 400 px and 1400 px, and restore a VFS snapshot into the editor buffer. They inspect results from the compiled module rather than a mock or a hand-written WAT substitute. `make preview` runs the same suite against the committed `docs/preview/aurora.wasm`, so a stale preview module fails.
- **Preview browser test** (`os/tests/preview_browser.py`) executes the real `host.js` in Chromium against a local static server. It presses `Ctrl+K` before any click, opens the Terminal from its icon, runs shell commands, clicks the wallpaper, reloads, uses a real touch tap and a CDP title drag at 400 px, and rejects any request outside the test origin. It also has the screenshot mode described below. CI installs Chromium and runs `make preview-browser`; `make verify` stays browser-free.
- **QEMU tests** read the real serial console, issue shell commands, verify timer ticks and both worker counters advance, exercise the in-memory VFS, inject keyboard events, and compare framebuffer screendumps (the crop comes from the kernel's boot geometry, and the animated backdrop is excluded, so a time-only change cannot fake an app switch). They focus the terminal, type `calc 42` one key at a time, assert the serial log and UI counter, confirm the terminal pixels change, and type `open x` to verify marker translation. The window-manager block opens every app, checks `windows`/`focusapp`, cycles with `Alt+Tab`, opens and filters the launcher (`Ctrl+K`, `files`, `Enter`), cycles the theme (`Ctrl+T`), minimizes (`Ctrl+M`), and closes (`Ctrl+W`). Shell checks cover `tree /etc`, `stat /etc/hostname`, `theme`, `bookmark`, and `bookmarks`. Three typed `help` runs overflow the 64-line scrollback; the test asserts auto-follow, `Page Up` pause, `Home`, and `End` resume. The same flow boots either the direct ELF or the GRUB ISO. `--session-dir` writes the ordered PNG evidence; `--evidence-dir` writes the terminal scroll frames.
- **Repository checks** parse every project TOML and YAML file, reject duplicate YAML keys and invalid workflow structure, require pinned action versions, syntax-check bash and Python files, check local Markdown links/newlines, require core docs, fail if JavaScript/TypeScript source files or a root Node package appear outside the one preview host, and verify that `docs/preview/index.html` loads exactly one local `host.js`, that `ASSET_VERSION` matches the script version, that the module URL is versioned, and that no remote asset is loaded.

## Local baseline

On 11 December 2026 `make verify` produced 120 unit and 19 integration tests,
38 Wasmtime ABI checks, and 48 QEMU checks for each of the direct ELF, primary
ISO, and forced fallback ISO paths. The primary ISO was built with
`GRUB path: grub-mkrescue`; the fallback reported
`GRUB path: grub-mkimage+xorriso`. The same run rejected a data-only ISO and
restored the primary image. Exact commands, sizes, and GitHub run ids are in
[the CI record](CI.md).

## QEMU screen-session evidence

This command boots the real GRUB ISO, writes the ordered frames from one run,
and runs the full 48-check ISO suite. It is the exact command that produced
every file in the table.

```sh
python3 os/scripts/qemu-test.py --iso --session-dir docs/images/boot-session
```

| File | What the frame shows |
| --- | --- |
| `images/boot-session/boot-01.png` | SeaBIOS reports `Booting from DVD/CD...` |
| `images/boot-session/boot-02.png` | First Rust desktop frame; floating Overview window and live `IP` counter |
| `images/boot-session/boot-03.png` | Later boot frame; the live `IP` counter advanced |
| `images/boot-session/terminal-command.png` | Graphical terminal after typing `calc 42`; output `42` |
| `images/boot-session/terminal-overflow.png` | Terminal after three `help` runs; output overflows the viewport |
| `images/boot-session/workspace-files.png` | Files window listing the in-memory VFS and its working directory |
| `images/boot-session/workspace-monitor.png` | Monitor window with live kernel-thread counters |
| `images/boot-session/workspace-render-lab.png` | Render Lab window with the Rust HTML/CSS layout |
| `images/boot-session/desktop-windows.png` | Five cascaded windows with the focused one live and the others as app cards |
| `images/boot-session/focus-terminal.png` | `Alt+Tab` moved focus to Terminal; its page is now live |
| `images/boot-session/launcher.png` | `Ctrl+K` launcher with the unfiltered app list |
| `images/boot-session/launcher-filter.png` | Launcher filtered by `files`; Files is the first result |
| `images/boot-session/theme-cyan.png` | `Ctrl+T` switched the accent to cyan; Files window is focused |

The frames prove the screen output of this QEMU run. They do not prove input
latency, physical hardware output, or the behavior of a different QEMU or VGA
implementation; the serial assertions in the same run cover the state changes.
The screenshots are regenerated, not hand-edited.

## WebAssembly preview evidence

Build and serve the preview:

```sh
make preview
python3 -m http.server 3000 -d docs
# open http://127.0.0.1:3000/preview/
```

On 11 December 2026 Playwright runs against the published page and a local
server reported:

- the page opened directly into a desktop: wallpaper, a grid of seven icons
  (Terminal, Files, Editor, Settings, Monitor, Calculator, Documents), a top
  bar with the local clock, and a six-app dock; there are no tabs and no
  top-level app switch;
- clicking the Terminal icon opened a window; `ls /` listed the VFS,
  `calc (2+3)*4` returned `20`, and `theme cyan` changed the accent on the top
  bar, icons, dock, window borders, and app headings;
- clicking Settings, then the `amber accent` row, changed the theme; clicking
  Calculator keys produced `7`, `75`, then `75` after `=`; Files listed and
  opened `/home/user/notes.txt`; Documents opened its four notes; Monitor showed
  live scheduler and allocator data; typing in Editor saved into the same VFS;
- with two windows open, Alt+Tab changed focus, the amber dot minimized, the
  window strip restored the minimized window, the green dot maximized and
  restored, the bottom-right corner resized (1075x579 to 915x459), and the pink
  dot closed the window;
- a drag on the title bar moved the Terminal from 162,128 to 262,201; at
  1400x900 every window stayed inside the bounds; at 400x640 a touch tap opened
  a window and a touch drag moved it, and every window stayed inside the screen;
- after a wallpaper click, `focus` was `-1` and typed text did not reach the
  shell (`input` stayed empty);
- a reload kept the theme (`cyan`) and the editor note (111 bytes); the note
  was written by typing into the Editor window;
- the page loaded only its own `host.js` and `aurora.wasm` (the committed
  module is 492,637 bytes, `wc -c docs/preview/aurora.wasm`); it makes no
  third-party request (`check_repo.py` enforces the one local script and no
  remote asset).

The final deployment was rechecked after the asset-version fix: the page loaded
`host.js?v=4`, the module fetch returned 492,637 bytes, `Ctrl+K` opened the
launcher with no prior click, and the seven icons, clock, dock, windows, shell,
theme, reload, and touch drag still worked. The screenshots below were captured
from that deployment in a fresh browser context.

Screenshots, all at the final module:

| File | Viewport | What it shows |
| --- | --- | --- |
| `docs/images/preview-desktop.png` | 1400x900 | The desktop with the Terminal window after `ls /`, `calc (2+3)*4`, and `theme cyan` |
| `docs/images/preview-window-drag.png` | 1400x900 | The same window after a title-bar drag |
| `docs/images/preview-phone.png` | 400x640 | The desktop at phone width: icon grid, clock, window strip, dock |

Regenerate all three from the committed page with one command:

```sh
make preview
python3 -m pip install -r tools/requirements-browser.txt
python3 -m playwright install --with-deps chromium
python3 os/tests/preview_browser.py --screenshots docs/images
```

The script serves `docs/`, uses a 1400x900 viewport for the desktop and drag
images, and a 400x640 touch viewport for the phone image. CI runs the same host
test without `--screenshots`. `make verify` does not install a browser; it
proves the module ABI and the desktop input path.

## Terminal overflow evidence

These images come from the typed-command sequence in the QEMU suite. The terminal is overflowed with three `help` runs, so the document is much taller than its viewport.

![Terminal follows the newest output at the bottom of the overflow](images/terminal-follow.png)

*Auto-follow: the newest command output and prompt stay visible.*

![Terminal paused with older output after Page Up](images/terminal-paused.png)

*`Page Up` pauses follow and moves into older scrollback; the newest prompt is no longer visible.*

![Terminal at the newest output after End](images/terminal-resumed.png)

*`End` (and typing) resumes follow and returns to the bottom; the serial-checked `kinfo` values cover the same state transitions.*

Regenerate them with:

```sh
python os/scripts/qemu-test.py --evidence-dir docs/images
```

## CI workflow

`.github/workflows/ci.yml` has two jobs. **Repository, Rust, and WebAssembly
verification** runs the repository checks (which include Python and bash
syntax and the preview boundary), `rustfmt --check`, Rust core tests,
target-aware Clippy with `-D warnings`, the WebAssembly build, 38 Wasmtime
checks, the committed preview module's ABI checks, and the WASM artifact
upload. **QEMU boot verification (direct ELF, GRUB ISO, forced fallback)**
installs GRUB and QEMU, builds the images, boots both primary paths, rejects a
generated data-only ISO, and builds plus boots the forced `grub-mkimage` +
`xorriso` fallback. The `.iso` and `.elf` artifacts are uploaded only after both
jobs succeed. GitHub Pages serves `docs/` from `main`, including the preview.

Clippy runs for the host, WebAssembly, and freestanding kernel targets with `-D warnings`; the baseline is clean under the stable toolchain. CI enforces a full-tree `rustfmt --check`; see `AGENTS.md` before changing that policy.

## Reporting results honestly

A source checkout alone does not prove a kernel boots. Record the exact command, target, QEMU version, and serial log when reporting a hardware/QEMU result. If Rust, Wasmtime, GRUB, or QEMU is unavailable, say which layer was not run; do not substitute a generated success message for a test.
