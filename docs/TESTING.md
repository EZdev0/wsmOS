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
| `make preview` | Rebuilds the module, copies it to `docs/preview/aurora.wasm`, and runs the 41-check ABI suite against that committed copy | Rust WASM target, Python Wasmtime |
| `make preview-browser` | Starts a local server and drives `host.js` in Chromium: boot tap on a phone, first-load `Ctrl+K`, icon click, terminal typing, theme, wallpaper blur, reload, touch drag, and the no-third-party-request check (21 checks). CI runs it; `make verify` does not install a browser | Playwright and Chromium |
| `make kernel` | Builds the freestanding kernel ELF image | Rust kernel target, `objcopy` |
| `make tools` | Extracts GRUB, xorriso, and QEMU under the ignored `os/.tools/` prefix when the host has no root access; exits immediately when the host tools exist | Python 3.11+, network, `dpkg-deb` |
| `make image` | Builds the GRUB BIOS ISO with `grub-mkrescue -d`, falls back to `grub-mkimage` + `xorriso` when needed, checks the Multiboot image when `grub-file` is present, and rejects an ISO without a full-line El Torito boot record | Kernel tools, GRUB tools, and `xorriso` |
| `./os/scripts/build-iso.sh --check-iso PATH` | Validates an existing ISO and exits non-zero for a missing or data-only image | `xorriso` |
| `./os/scripts/test-iso-guard.sh` | Creates a data-only ISO and asserts that `--check-iso` rejects it | `xorriso` |
| `make qemu-test` | Direct Multiboot boot, COM1 shell, scheduler progress, VFS operations, keyboard IRQ, window manager, launcher, themes, and framebuffer output (48 checks; `--app-screenshots DIR` adds 19 kernel page-capture checks) | Kernel image, QEMU |
| `make qemu-iso` | The same 48 smoke checks, booting the generated GRUB ISO | ISO, QEMU |

## One-command gate

```sh
make verify
```

This is the single local command for the full check. It requires the real
`grub-mkrescue` path for the primary image, boots the direct ELF and the ISO,
rejects a data-only ISO, boots the forced `grub-mkimage` + `xorriso` fallback,
and rebuilds the primary image at the end.

Real output from 12 December 2026 (exit status 0):

```text
Repository checks passed: 12 Markdown files, 5 TOML files, 1 YAML workflow/config files, 6 shell scripts, 6 Python files, 1 JavaScript/TypeScript files.
test result: ok. 132 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
41 Wasmtime smoke checks passed
Built .../aurora-kernel.elf (409888 bytes)
ISO check: El Torito boot record present
Built .../aurora.iso (3112960 bytes); GRUB path: grub-mkrescue
48 QEMU boot tests passed (ELF)
48 QEMU boot tests passed (ISO)
ISO guard rejected the data-only image
Built .../aurora.iso (942080 bytes); GRUB path: grub-mkimage+xorriso
48 QEMU boot tests passed (ISO)
Built .../aurora.iso (3112960 bytes); GRUB path: grub-mkrescue
verify: all local gates passed
```

The command does not cover physical hardware, mouse input, a network stack,
persistent kernel storage, UEFI, SMP, or performance. It runs in QEMU only and
does not measure code coverage.

## What is asserted

- **Core tests** cover URL resolution, HTTP parsing, malformed/hostile HTML and CSS, style/layout behavior, framebuffer clipping and color conversion, desktop viewport/composition, keyboard decoding (shift, caps lock, releases, arrows, function keys, Ctrl/Alt/Tab), the window manager (open/focus/close/minimize/maximize/move/resize/clamp/cycle), app identity round-trips (digit, F-key, scancode, title, address, and dock label agree for every app), launcher ranking (including `files` above Terminal), themes (accent, wallpaper, motion, `set`), terminal scrollback/input bounds/history recall/line kill/marker translation/HTML escaping, VFS operations/snapshots, shell completion/`tree`/`stat`/`storage`/`bookmark`/`theme`, and scheduler accounting.
- **Wasmtime smoke tests** call exported version, shell, VFS, URL, HTTP, browser-layout, pixel-render, link-hit-test, and history functions. They also drive the desktop ABI exactly as the browser host does: initialize a session, copy a full RGBA frame, tap an app icon, type into the focused terminal, run the shell, change the theme, drop focus on the wallpaper, resize to 400 px and 1400 px, and restore a VFS snapshot into the editor buffer. They inspect results from the compiled module rather than a mock or a hand-written WAT substitute. `make preview` runs the same suite against the committed `docs/preview/aurora.wasm`, so a stale preview module fails.
- **Preview browser test** (`os/tests/preview_browser.py`) executes the real `host.js` in Chromium against a local static server. It waits for the boot readiness flag, presses `Enter`, checks the desktop and the launcher shortcut before any click, opens the Terminal from its icon, runs shell commands, clicks the wallpaper, reloads, uses a real touch tap and a CDP title drag at 400 px, and rejects any request outside the test origin. It also has the screenshot mode described below. CI installs Chromium and runs `make preview-browser`; `make verify` stays browser-free.
- **QEMU tests** read the real serial console, issue shell commands, verify timer ticks and both worker counters advance, exercise the in-memory VFS, inject keyboard events, and compare framebuffer screendumps (the crop comes from the kernel's boot geometry, and the animated backdrop is excluded, so a time-only change cannot fake an app switch). They focus the terminal, type `calc 42` one key at a time, assert the serial log and UI counter, confirm the terminal pixels change, and type `open x` to verify marker translation. The window-manager block opens every app, checks `windows`/`focusapp`, cycles with `Alt+Tab`, opens and filters the launcher (`Ctrl+K`, `files`, `Enter`), cycles the theme (`Ctrl+T`), minimizes (`Ctrl+M`), and closes (`Ctrl+W`). Shell checks cover `tree /etc`, `stat /etc/hostname`, `theme`, `bookmark`, and `bookmarks`. Three typed `help` runs overflow the 64-line scrollback; the test asserts auto-follow, `Page Up` pause, `Home`, and `End` resume. The same flow boots either the direct ELF or the GRUB ISO. `--session-dir` writes the ordered PNG evidence; `--evidence-dir` writes the terminal scroll frames. `--app-screenshots DIR` opens Overview, Browser, Editor, Settings, and Calculator through F1/F2 and the launcher, writes a full-screen and kernel-logged viewport PNG for each, and gates each crop on cream-paper coverage, brightness, and page-to-page change.
- **Repository checks** parse every project TOML and YAML file, reject duplicate YAML keys and invalid workflow structure, require pinned action versions, syntax-check bash and Python files, check local Markdown links/newlines, require core docs, fail if JavaScript/TypeScript source files or a root Node package appear outside the one preview host, and verify that `docs/preview/index.html` loads exactly one local `host.js`, that `ASSET_VERSION` matches the script version, that the module URL is versioned, and that no remote asset is loaded.

## Local baseline

On 12 December 2026 `make verify` produced 132 unit and 19 integration tests,
41 Wasmtime ABI checks, and 48 QEMU checks for each of the direct ELF, primary
ISO, and forced fallback ISO paths. The primary ISO was built with
`GRUB path: grub-mkrescue`; the fallback reported
`GRUB path: grub-mkimage+xorriso`. The same run rejected a data-only ISO and
restored the primary image. Exact commands, sizes, and GitHub run ids are in
[the CI record](CI.md).

The kernel page-surface follow-up adds two core tests and an optional QEMU
capture stage: `cargo test -p aurora` reports 134 unit and 19 integration
tests, the default QEMU suite stays at 48 checks, and
`qemu-test.py --app-screenshots DIR` reports 67. The clean kernel run on
12 December 2026 exited 0 with all 67 checks.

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
| `images/boot-session/boot-02.png` | First desktop frame after boot: the Overview window over the new glass shell |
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

The current shell opens on a Rust-painted boot screen. The screen reports the
shared core state, the VFS node count, and the ten-app manifest. Readiness is
structural: the session exists only after the core, VFS, shell, and window
manager are built, so `Enter` or a tap works immediately. The screen then lifts
away over 260 ms of host time; `desktop_animating()` tells the host when another
frame is needed, and the host returns to its idle cadence when the motion
settles. The motion switch and `prefers-reduced-motion` skip the lift and the
window scale.

Local checks on 12 December 2026 for this revision:

| Check | Result |
| --- | --- |
| `cargo test --manifest-path os/Cargo.toml -p aurora` | 134 unit + 19 integration tests passed |
| `cargo clippy` on host, `wasm32-unknown-unknown`, and `x86_64-unknown-none` | passed with `-D warnings` |
| `os/tests/wasm_smoke.py` | 41 Wasmtime ABI checks passed |
| `python3 scripts/check_repo.py` | passed: 12 Markdown, 5 TOML, 1 YAML, 6 shell, 6 Python, 1 JavaScript/TypeScript file |
| `cargo run -p aurora --example snapshot` | wrote boot, desktop, launcher, drag, and phone frames |

The Chromium host suite now waits for the boot readiness flag, presses `Enter`,
and then checks the desktop, the launcher shortcut, the seven icons, the shell,
focus loss, the editor file across a reload, and the touch drag at 400 px. It
contains 21 checks and runs in CI; this rootless container cannot launch
Chromium, so the same core flows were also checked by hand in the Freebuff
cloud browser at 1400 and 400 px: boot tap, Terminal, `calc 42`, launcher,
reduced motion, and a phone-size tap.

Screenshots, generated by the shared compositor through
`os/crates/aurora/examples/snapshot.rs`:

| File | Viewport | What it shows |
| --- | --- | --- |
| `docs/images/preview-boot.png` | 1400x900 | The boot screen with the wordmark, orbit, live VFS count, and Enter action |
| `docs/images/preview-desktop.png` | 1400x900 | The desktop with the Terminal window after `ls /` and `calc (2+3)*4` |
| `docs/images/preview-launcher.png` | 1400x900 | The launcher over the running desktop, with the ten-app manifest |
| `docs/images/preview-window-drag.png` | 1400x900 | The same window after a title-bar drag |
| `docs/images/preview-phone.png` | 400x640 | The desktop at phone width: two icon columns, clock, and six-slot dock |

Regenerate the compositor snapshots, then convert them to PNG:

```sh
cargo run --release --manifest-path os/Cargo.toml -p aurora \
  --example snapshot -- /tmp/aurora
```

```python
from PIL import Image
for name in ("boot", "desktop", "launcher", "drag", "phone"):
    Image.open(f"/tmp/aurora-{name}.ppm").save(f"docs/images/preview-{name}.png")
```

A browser capture uses the same host test as CI:

```sh
make preview
python3 -m pip install -r tools/requirements-browser.txt
python3 -m playwright install --with-deps chromium
python3 os/tests/preview_browser.py --screenshots docs/images
```

`make verify` does not install a browser; it proves the module ABI and the
shared desktop input path.

### Visual acceptance, 2026-12-12

These are real Chromium captures of the WebAssembly shell, not compositor
snapshots. Playwright set the CSS viewport and used `scale: "css"`, so the PNG
files are exactly 1024x768 and 412x915.

| 1024x768 | 412x915 | What it shows |
| --- | --- | --- |
| [`boot-1024.png`](images/ui-review/boot-1024.png) | [`boot-412.png`](images/ui-review/boot-412.png) | Sans display wordmark, grid, orbit, status row |
| [`desktop-1024.png`](images/ui-review/desktop-1024.png) | [`desktop-412.png`](images/ui-review/desktop-412.png) | Icon tiles, dock, proportional watermark |
| [`launcher-1024.png`](images/ui-review/launcher-1024.png) | [`launcher-412.png`](images/ui-review/launcher-412.png) | Search, card grid, footer |
| [`launcher-hover-1024.png`](images/ui-review/launcher-hover-1024.png) | | Second card lifted under the pointer |
| [`docs-1024.png`](images/ui-review/docs-1024.png) | [`docs-412.png`](images/ui-review/docs-412.png) | Cream document window with sans type |
| [`docs-detail-1024.png`](images/ui-review/docs-detail-1024.png) | | Detail page (`What was merged`) |
| [`terminal-1024.png`](images/ui-review/terminal-1024.png) | [`terminal-412.png`](images/ui-review/terminal-412.png) | Terminal-only 8x8 text, word-safe wrapping |
| [`browser-1024.png`](images/ui-review/browser-1024.png) | [`browser-412.png`](images/ui-review/browser-412.png) | Built-in Browser page on the cream surface |
| [`editor-1024.png`](images/ui-review/editor-1024.png) | [`editor-412.png`](images/ui-review/editor-412.png) | Editor with sans prose and cream document |
| [`settings-1024.png`](images/ui-review/settings-1024.png) | [`settings-412.png`](images/ui-review/settings-412.png) | Settings links in the readable lime step |
| [`calculator-1024.png`](images/ui-review/calculator-1024.png) | [`calculator-412.png`](images/ui-review/calculator-412.png) | Calculator text surface |
| [`render-lab-1024.png`](images/ui-review/render-lab-1024.png) | | Render Lab on the same shared page CSS |

Token comparison against the reference:

| Token | Target | In this shell |
| --- | --- | --- |
| Base | `#1b241e` | Window glass tint, document ink, boot background family |
| Accent | `#c9f57a` | Boot CTA, boot dots, dock glyphs, launcher category labels, `AXIOM / 1.0` |
| Cream content | `#f6f7f4` | Document and app page fill, window body |
| Radii | 16-24 px | Cards 16, windows 18, launcher 22, boot CTA 23 |

Document link text uses a readable lime step (`#5f841f`) on the cream page;
pure `#c9f57a` remains the fill and label accent. The built-in Browser/Render
Lab pages, every web-shell app page, and the kernel app pages load their style
from the same `pages::PAGE_CSS` constant, so a navy page cannot return through
one owner. Every text surface except the Terminal uses the proportional Inter
atlas. The 8x8 raster face is reached only by `aurora://terminal` pages; a
matrix test opens all ten app pages and asserts that only Terminal has a mono
layout item.

## Kernel app-page evidence

This command boots the real kernel, opens the five shared pages, and writes
two PNGs per app. The full frame is 1024x768 QEMU output; the page crop is
779x454, taken from the kernel's logged `[ui] content=WxH+X+Y` rectangle.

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

Cream paper counts both documented page tones: body `#f6f7f4` and the
hero/card/table tint `#eef0e8`. Overview and Browser are lower because their
cards and tables cover more of the viewport; a dark page still fails the
brightness gate. The same run checks that each page crop differs from the
previous one, so a stale frame cannot pass. All five pages use
`pages::PAGE_CSS`, and the page-set test in `pages.rs` asserts the cream
background and no `MONO` layout item for Overview and the three app pages.

The kernel Editor, Settings, and Calculator pages are intentionally short:
the kernel defers those apps to the terminal. Their surface matches the
shared document look; their content is not the browser desktop's full app.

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
target-aware Clippy with `-D warnings`, the WebAssembly build, 41 Wasmtime
checks, the committed preview module's ABI checks, and the WASM artifact
upload. **QEMU boot verification (direct ELF, GRUB ISO, forced fallback)**
installs GRUB and QEMU, builds the images, boots both primary paths, rejects a
generated data-only ISO, and builds plus boots the forced `grub-mkimage` +
`xorriso` fallback. The `.iso` and `.elf` artifacts are uploaded only after both
jobs succeed. GitHub Pages serves `docs/` from `main`, including the preview.

Clippy runs for the host, WebAssembly, and freestanding kernel targets with `-D warnings`; the baseline is clean under the stable toolchain. CI enforces a full-tree `rustfmt --check`; see `AGENTS.md` before changing that policy.

## Reporting results honestly

A source checkout alone does not prove a kernel boots. Record the exact command, target, QEMU version, and serial log when reporting a hardware/QEMU result. If Rust, Wasmtime, GRUB, or QEMU is unavailable, say which layer was not run; do not substitute a generated success message for a test.
