# Merge record: three archives into one desktop

This document records what was inside the supplied archives, what was kept, ported, or dropped, and how each ported feature is tested. It is evidence, not a plan.

## Where the archives were

The archives are not in the working tree. They are stored in this repository's history in commit `bec8cd8059f71d89d738cb8213dd32cbdf2f656a`:

| Archive | Bytes | Top two levels | Language, build, entry | Tests | Docs | Runs |
| --- | ---: | --- | --- | --- | --- | --- |
| `aurora-os-Firebase-main.zip` | 363,138 | `aurora-os-Firebase-main/` with `src/app`, `src/components/aurora`, `src/components/ui`, `src/lib`, `.idx`, `DEBUG` | TypeScript/React, Next.js 15, Tailwind, shadcn UI; entry `src/app/page.tsx`; 79 `.tsx`, 9 `.ts` | No automated tests; `test_results.md` is a manual mobile test log in German | 29 Markdown files (01-Project-Structure ... 08-Advanced-MCP-Integration) | Browser simulation only. Not installed here: no `node_modules` was shipped, and this repository does not run a Node stack |
| `build-a-custom-operating-system.zip` | 207,373 | `os/` (`Cargo.toml`, `crates/aurora`, `crates/aurora-kernel`, `crates/aurora-wasm`, `scripts`, `tests`), `src/app`, `src/db`, `docs` | Rust `no_std` core + x86_64 kernel + WASM crate, Cargo; Next.js shell for the web app; entry `os/crates/aurora-kernel/src/main.rs` | `cargo test -p aurora`, `os/tests/wasm_smoke.py`, `os/scripts/qemu-test.py` | `docs/ARCHITECTURE.md`, `docs/TESTING.md`, `docs/TODO.md` | Yes: this is the direct ancestor of the current Rust core. This repository's Rust tests, which evolved from it, pass here |
| `operating-systemwsm.zip` | 400,872 | root with `src/apps`, `src/components`, `src/os`, `native/axiom-kernel`, `docs` | TypeScript/React, Vite 7 + React 19; entry `src/main.tsx`; 18 `.tsx`, 12 `.ts`; native Rust reference crate with 179 lines | `src/os/tests.ts` (195 lines of in-app deterministic assertions), native `cargo test` | `README.md`, `docs/ARCHITECTURE.md`, `docs/SECURITY.md` | Browser build is self-contained with `npm run build`. Not installed here. The native crate is a small arithmetic reference, not an OS |

Reproduction:

```sh
git show bec8cd8059f71d89d738cb8213dd32cbdf2f656a:aurora-os-Firebase-main.zip > /tmp/arena/aurora-os-Firebase-main.zip
git show bec8cd8059f71d89d738cb8213dd32cbdf2f656a:build-a-custom-operating-system.zip > /tmp/arena/build-a-custom-operating-system.zip
git show bec8cd8059f71d89d738cb8213dd32cbdf2f656a:operating-systemwsm.zip > /tmp/arena/operating-systemwsm.zip
unzip -q /tmp/arena/operating-systemwsm.zip -d /tmp/arena/axiom
```

The extracted trees are ignored scratch data (`os/.tools/arena/` is gitignored); no archive, extracted source, ISO, ELF, or build output is committed.

## Decision table

"Keep" means the piece already existed in the Rust core and stayed. "Port" means the idea was reimplemented in Rust in this repository. "Drop" means it cannot be honest in this system, with the reason.

| Piece | What it does | Quality | Decision | Reason |
| --- | --- | --- | --- | --- |
| Rust `no_std` core (`os/crates/aurora`) from the seed archive | URL/HTTP parsing, HTML/CSS, layout, raster, VFS, scheduler model, shell, terminal | Real, tested, 5,033 lines in 15 modules | **Keep** | It is this repository's ancestor and still the shared core; rewriting it would be churn |
| x86_64 kernel, boot path, PIC/PIT/PS/2, VBE (`os/crates/aurora-kernel`) | Boots the Rust core on bare metal | Real, exercised by QEMU | **Keep** | It is the product; the merge must run here |
| Window manager (`aurora-os.tsx`, `OSWindow.tsx`, `kernel.ts`) | Floating windows, focus, z-order, minimize/maximize, drag/resize | Good interaction model, but browser-only state | **Port** | Rebuilt as `os/crates/aurora/src/wm.rs`: floating cascade, focus, z-order, minimize, close, maximize, move/resize, cycle. Unit tests plus 13 QEMU checks |
| Application registry and launcher (`app-registry.ts`, `manifest.ts`) | App metadata and a searchable launcher | Small and clear | **Port** | `os/crates/aurora/src/apps.rs`: six-app manifest, shortcuts, ranked `launch_filter` (name > short/keyword > description). Ctrl+K launcher is wired in `main.rs` |
| Theme system (Settings app, `Wallpaper.tsx`) | Accent colors, wallpapers, motion preference | Present but coupled to CSS variables | **Port** | `os/crates/aurora/src/theme.rs`: four accents, three wallpapers, motion flag, `theme` command, Ctrl+T cycle. Tested in unit tests and QEMU |
| Virtual filesystem (`filesystem.ts`, `filesystem-utils.ts`) | Parent-pointer tree, normalized paths, create/copy/move/delete, sizes | Good model; the Rust VFS already has the same operations | **Keep + extend** | Rust VFS stays. Added `tree`, `stat`, `storage` commands and a Files app that shows its working directory |
| Shell tokenizer and completion (`shell.ts`) | Quote-aware tokenizer, history, completion, redirection | Good, 218 lines, with in-app assertions | **Port (subset)** | Rust shell gains Tab completion and Up/Down history recall; redirection is not added because the kernel shell's contract is one command per line and the VFS write API is already reachable through `write` |
| Terminal behavior (`TerminalApp.tsx`, `shell.ts`) | History, prompt, scrolling, command output | Good | **Port (subset)** | `terminal.rs`: bounded input, history recall, Ctrl+U kill line, viewport clamp. Covered by unit tests and QEMU terminal checks |
| Bookmarks and page history (`BrowserApp.tsx`) | Bookmarks, back/forward, page actions | Good, browser-specific storage | **Port (subset)** | `bookmark`/`bookmarks` commands and a bookmark strip in the Browser page; back/forward already existed in the Rust browser |
| Document renderer (`renderer.ts`, 613 lines) | Sanitization, selectors, layout, paint commands, hit testing | Serious work, but a JavaScript duplicate of the Rust engine | **Drop** | The Rust engine (`html.rs`, `css.rs`, `style.rs`, `layout.rs`, `raster.rs`, `browser.rs`) is the one that runs in the kernel; porting a second renderer would create two half-projects |
| WebAssembly Lab / WAT assembler (`WasmLabApp.tsx`, `wabt`) | Assembles and runs WebAssembly in a worker | Real in the browser, but needs a JS assembler and worker | **Drop** | The kernel has no WASM interpreter or JIT, and `wabt` is JavaScript. Shipping a fake assembler would be dishonest. The real WASM target remains the AOT-compiled shared core, shown in the preview |
| Persistence through `localStorage` / IndexedDB | Saves the simulated VFS | Fine in a browser | **Port (host-level)** | The kernel VFS is in-memory by design (no block device). The WebAssembly preview saves and restores the *same* Rust VFS through `fs_snapshot`/`fs_restore` + `localStorage`. No kernel persistence is claimed |
| Drag-and-drop desktop icons, context menus, mobile gestures | Desktop interaction | Works only with mouse/touch events | **Drop** | The kernel input path is PS/2 keyboard only; there is no mouse driver. Keyboard shortcuts replace the reachable actions |
| Boot sequence, BIOS setup, simulated services, event log, crash recovery | Browser theater around a fake machine | Polished simulation, not hardware | **Drop** | The kernel has a real Multiboot/GRUB boot path, real serial log, and real PIT/PS/2. A simulated BIOS would obscure that evidence |
| AI app generator (Genkit/Google AI), Firebase | Generates apps from prompts | Requires cloud keys and a Node runtime | **Drop** | No network stack in the kernel, no Node in the product boundary, and it cannot run offline |
| shadcn/Radix UI kit, Tailwind, Framer Motion | Web component library | Good for the browser apps | **Drop** | React/Next/Tailwind are outside the Rust-only boundary and do not run on bare metal |
| Axiom native `axiom-kernel` crate | `add`, `mix32`, `fib`, `is_prime`, `fnv1a`, `blend`, `next_ready` with tests | Clean, but 179 lines of arithmetic helpers | **Drop** | The Rust core already has blending and a round-robin scheduler; copying these would add dead code, not desktop behavior |

## The one function

The merge target is **one desktop session**, not two applications side by side:

```
GRUB/Multiboot -> kmain
  -> Os (VFS, scheduler, terminal pages, browser)
  -> WindowManager (floating windows over one screen Rect)
  -> DesktopRenderer (wallpaper, top bar, windows, dock, launcher)
  -> shell / terminal / files / browser / monitor / render lab
```

The shell and the desktop share the same `Os`. A command typed in the terminal changes the same VFS that the Files window lists; `theme` changes the same `Theme` the compositor draws; `open` focuses the same `WindowManager` the dock shows; `bookmark` updates the Browser window. The kernel's `Ui` owns the single `Framebuffer` and paints a full frame each redraw, with the focused window carrying live page pixels and background windows carrying a labelled app card (a deliberate memory bound, documented in [ARCHITECTURE.md](ARCHITECTURE.md)).

## Takeover table

| Feature from the archives | What it is now | How it is tested |
| --- | --- | --- |
| Floating windows, focus, z-order | `wm.rs`: `open`, `focus`, `close`, `minimize`, `toggle_maximize`, `move_focused`, `resize_focused`, `cycle`; bounds clamp | Unit tests in `wm.rs`; QEMU: F2 opens Browser, F3 Terminal, Alt+Tab changes `focusapp`, Ctrl+M minimizes, Ctrl+Space maximizes, Alt+arrows move/resize, Ctrl+W closes |
| App launcher with search | `apps.rs` manifest + ranked `launch_filter`; Ctrl+K overlay with query, Enter opens first match | Unit tests in `apps.rs` (including "files" ranking above Terminal); QEMU launcher open/filter/open checks and screenshots |
| Themes | `theme.rs` accents (lime, cyan, amber, violet), wallpapers (field, grid, noir), motion flag; `theme` command and Ctrl+T | Unit tests in `theme.rs`; QEMU `theme cyan` check + screenshot |
| Files view | Files window lists the real VFS and shows `cwd`; `tree`, `stat`, `storage` shell commands | Unit tests in `shell.rs` and `vfs.rs`; QEMU `tree /etc` and Files screenshot |
| Terminal behavior | Bounded input, history recall, Ctrl+U, Tab completion, scrolling | Unit tests in `terminal.rs` and `shell.rs` (completion); QEMU terminal command/overflow checks |
| Bookmarks and page history | `bookmark`/`bookmarks`, bookmark strip in the Browser page, existing back/forward | Unit tests in `shell.rs`; browser render tests |
| Keyboard shortcuts | F1-F6 apps, Alt+Tab cycle, Ctrl+K launcher, Ctrl+T theme, Ctrl+M minimize, Ctrl+W close, Ctrl+Space maximize, Alt+arrows move/resize | `input.rs` tests; QEMU shortcut checks |
| WebAssembly app host | The AOT `aurora-wasm` module exposes the same compositor, window manager, theme, shell, and VFS as a desktop session. `docs/preview/` copies its framebuffer into one canvas and forwards pointer and key events; the boot screen and shell motion are Rust frames | 41 Wasmtime ABI checks, including against the committed preview module; browser run recorded in [TESTING.md](TESTING.md) |
| Persistence | Preview uses one shared `Os`: `fs_snapshot`/`fs_restore` save the VFS and the theme in `localStorage`; kernel VFS stays in-memory | Wasmtime snapshot/restore and editor-reload checks; browser reload check recorded in [TESTING.md](TESTING.md) |

## Not merged, on purpose

- No React, Next.js, Tailwind, Firebase, Genkit, `wabt`, Node package, or second build system. `scripts/check_repo.py` keeps the language boundary, with one documented exception: `docs/preview/host.js`, the browser glue for the published preview.
- No fake drivers or simulated hardware. The kernel keeps its real Multiboot, serial, PIT, PS/2, PCI, and VBE paths.
- No mouse support. The archives' drag-and-drop cannot be honest without a PS/2 mouse driver, so the reachable actions are keyboard-driven.

## Reproduce the review

```sh
git show bec8cd8059f71d89d738cb8213dd32cbdf2f656a:operating-systemwsm.zip > /tmp/arena/operating-systemwsm.zip
unzip -q /tmp/arena/operating-systemwsm.zip -d /tmp/arena/axiom
find /tmp/arena/axiom -maxdepth 2 -mindepth 1 | sort
wc -l /tmp/arena/axiom/src/os/*.ts /tmp/arena/axiom/native/axiom-kernel/src/lib.rs
```
