# Errors and fixes

Each entry records a real failure, its root cause, the fix, and the check that
proves the fix. Dates are Europe/Berlin.

## 2026-12-12 - The boot gate made the Wasmtime icon check fail

**Symptom.** After the shell gained a boot screen, `os/tests/wasm_smoke.py`
failed at `icon tap opens and focuses a window`. The status still reported no
focused app.

**Root cause.** `desktop_init` now leaves the session in `ShellPhase::Boot`.
The test clicked the icon before the boot screen was ready and before pressing
`Enter`, so the session consumed the click as boot input and never opened a
window. The test assumed the first frame was already a desktop.

**Fix.** The ABI test renders 20 frames, sends `Enter`, renders 20 frames, and
asserts `phase == "desktop"` and `desktop_animating() == 0` before it clicks.
The Chromium suite waits for `"ready":true` and presses `Enter` after every
load.

**Verification.** `os/tests/wasm_smoke.py` now reports 41 checks passed.
`cargo test -p aurora` includes boot-gate and motion-settling tests.

**Prevention.** A new blocking state needs a host-level transition check, and
frame-driven tests must advance the animation clock instead of assuming the
first render is interactive.

**Follow-up, same day.** The 18-frame gate was itself a fake readiness signal.
The audit noted that the core is synchronous, so `boot_ready()` now returns the
structural `ready` field and both the boot button and input use it. The screen
still waits for `Enter` or a tap, but never for a timer.

## 2026-12-12 - Host leaked one WASM allocation per draw and per key

**Symptom.** The audit showed that `writeString()` called `aur_alloc` for the
clock on every frame and for every key, and never called `aur_free`. The new
60 fps boot loop made the leak continuous until the user entered.

**Root cause.** `callString` and the raw key path kept the pointer only long
enough for the call and dropped it. `restoreFiles` did the same with the saved
VFS buffer.

**Fix.** One `withString` wrapper frees in a `finally` block, `callString` uses
it, and `fs_restore` frees its buffer after the copy. Motion now also uses
`desktop_tick(ms)` so durations do not depend on refresh rate, the wallpaper
variants are distinct again, and reduced motion skips boot and window motion.

**Verification.** 128 unit + 19 integration tests and 41 Wasmtime checks pass.
A live Chromium session re-ran the boot loop plus the desktop flows; the
21-check CI script repeats them on every push.

## 2026-12-11 - Ctrl+K did nothing until the page was clicked

**Symptom.** On a fresh desktop, the top bar advertised `CTRL+K LAUNCH`, but
pressing `Ctrl+K` changed nothing. A pointer click first, then `Ctrl+K`, worked.

**Root cause.** `host.js` attached `keydown` to the canvas only. The browser
focus was on `<body>`, so the canvas listener never saw the key.

**Fix.** The key handler is on `window`, and `canvas.focus()` runs after a
successful start. The Rust session still ignores text unless a window has
focus, so wallpaper typing stays inert.

**Verification.** `os/tests/preview_browser.py` presses `Ctrl+K` before any
pointer click and fails unless the launcher opens. CI runs this browser check.

**Prevention.** Do not bind the only shortcut path to an element that has not
received focus. Test the first keystroke, not only a later one.

## 2026-12-11 - A cached old module made the live desktop fail after deployment

**Symptom.** After the Pages deployment, `https://ezdev0.github.io/wsmOS/preview/`
showed the new page title and loaded `host.js?v=2`, but `status()` failed with
`TypeError: api.desktop_status_json is not a function`. The page still reported
`ready() === true`.

**Root cause.** The browser had cached the old 308,639-byte `aurora.wasm` from
the previous deployment. The new host requested `aurora.wasm` with no version
query, so the cache key was unchanged. The host also set `api` before it
validated the required exports, and `ready()` tested only for `api`.

**Fix.** `host.js` now fetches the local module with the version in
`ASSET_VERSION`, the same version as its script tag. `ready()` uses a `started` flag that is set only after `desktop_init` and
the export check succeed, and a failed start clears `api`. `check_repo.py` now
requires the versioned module URL in the host.

**Verification.** A no-store fetch of the live module returned 495,104 bytes;
the new page loaded and `status()` returned a desktop session in the browser.
`node --check docs/preview/host.js`, `python3 scripts/check_repo.py`, and the
38-check ABI suite pass.

**Prevention.** Give every changed asset in a static deployment a changed URL.
Do not report ready before the full initialization path succeeds.

## 2026-12-11 - The published preview opened as a tabbed terminal demo, not a desktop

**Symptom.** `https://ezdev0.github.io/wsmOS/preview/` showed a page with
`Terminal`, `Files`, `Renderer`, and `About` tabs and no wallpaper, icons, dock,
or windows, although the Rust core already had a window manager and desktop.
The owner reported "wo ist der Desktop, es sollte ein ganzer Desktop sein, kein
Schauspiel, mit Apps und allem".

**Root cause.** The page host had been built as its own small HTML UI around
the shell and renderer ABI. It never called the desktop compositor or window
manager, so the browser showed a different product from the kernel.

**Fix.** The shared core gained `desktop_session.rs`, which owns one `Os`, the
window manager, the desktop renderer, app pages, pointer/key routing, and the
clock. `aurora-wasm` exports it as `desktop_*`. `docs/preview/index.html` is one
canvas plus a boot note, and `host.js` only copies the RGBA framebuffer with
`putImageData` and forwards pointer/key events. Seven manifest apps are
reachable from icons, the dock, the launcher, and keyboard shortcuts.

**Verification.** `make preview` builds and runs 38 Wasmtime checks including
session start, icon tap, shell `calc`, theme change, wallpaper blur, 400/1400 px
containment, and editor restore. Playwright on the page opened all seven apps,
dragged/resized/minimized/maximized/closed windows, used Alt+Tab, changed the
theme with `theme cyan`, kept a note across reload, and moved a window by touch
at 400 px. The page makes no third-party request.

**Prevention.** The browser UI must be the Rust desktop session; the host may
only transfer pixels and input. `docs/TESTING.md` now records the browser flow,
and `AGENTS.md` states the rule.

## 2026-12-11 - A second `Os` in the browser lost the editor text on reload

**Symptom.** The editor showed the typed note, but after a reload the note was
shorter than the text on screen, and a Wasmtime restore test found the editor
buffer still empty after `fs_restore`.

**Root cause.** `aurora-wasm` had two `Os` instances: the desktop session kept
its own, while `fs_*` and the editor path used a separate static one. The host
saved one VFS and the session edited the other.

**Fix.** The module now owns exactly one session `Os`; `fs_restore` feeds that
same VFS and calls `DesktopSession::reload_editor`, so the open editor page is
rebuilt from the restored file.

**Verification.** The 38-check suite covers snapshot/restore into the editor
buffer; Playwright reloaded the page and found the cyan theme and the 111-byte
note. `os/crates/aurora-wasm/src/lib.rs` no longer has a second static `Os`.

**Prevention.** Keep one state owner per module. A browser snapshot test must
read the state through the UI path, not only through the ABI that wrote it.

## 2026-12-11 - A renamed counter shadowed the `windows` field and failed Ctrl+W

**Symptom.** The ELF QEMU suite failed at `Ctrl+W closes a window` with
`windows=5` before and `windows=4` after, although one window did close. The
same run printed `ui_windows=8` in the same `kinfo` line.

**Root cause.** The test helper `field(text, "windows")` searches for the first
`windows=(\d+)` substring. After the counter `ui_ws` was renamed to
`ui_windows`, that earlier substring matched first and returned 8 instead of
the real `windows=5`.

**Fix.** The counter is now `ui_opens`, which does not contain the `windows=`
substring; the test reads `ui_opens` for the open count.

**Verification.** The ELF and ISO suites pass 48 checks again, including
`Ctrl+W closes a window` and `window opens are counted`.

**Prevention.** Do not give one machine-readable field a name that contains
another field's `key=` substring; the harness parsing is prefix-sensitive.

## 2026-12-11 - The preview page stayed on "Loading" because the host had a syntax error

**Symptom.** `docs/preview/index.html` loaded the module and the CSS, but the
note stayed at "Loading the Rust WebAssembly module...", the terminal stayed
empty, and no console error appeared in the first capture. The script tag was
present and `host.js` returned HTTP 200.

**Root cause.** The host's error-message string mixed quote styles
(`'<span ...' + error + "... </span>'`), so the whole script failed to parse.
The browser never executed it, which also explained the missing handlers and
the empty canvas. The first console listener was attached after load, so the
parse error was not captured.

**Fix.** The string now uses one quoting style, the temporary probes were
removed, and `node --check docs/preview/host.js` passes.

**Verification.** `node --check docs/preview/host.js` exits 0. A Playwright run
on the served page shows the module note, `calc (2+3)*4` returns `20`, a saved
file survives a reload, and the renderer paints the features page.

**Prevention.** Syntax-check the host before any browser claim; when a page
scripts silently, compare a DOM side effect (a handler or a global) instead of
only reading the page text.

## 2026-12-11 - The committed preview module was excluded by `.gitignore`

**Symptom.** `make preview` wrote `docs/preview/aurora.wasm`, but `git status`
showed only the HTML and `host.js`; the module would not be committed and Pages
would serve a broken preview.

**Root cause.** The repository ignores `*.wasm` to keep build output out of Git.

**Fix.** `.gitignore` now re-includes exactly `/docs/preview/aurora.wasm`. The
build output `os/dist/aurora.wasm` remains ignored, and `make preview` is the
only path that writes the committed copy.

**Verification.** `git check-ignore -v docs/preview/aurora.wasm` reports the
negation rule, and `make preview` runs 27 ABI checks against the committed file.

## 2026-12-11 - The launcher opened Terminal for the query "files"

**Symptom.** Typing `files` in the launcher and pressing `Enter` opened the
Terminal. The query did match Terminal because its description contains
"files", so the first result was the wrong app.

**Root cause.** The filter scanned name, short name, keywords, and description
in one pass, with no ranking, so results followed manifest order.

**Fix.** `apps::launch_filter` scores a name prefix highest, then name, short
name/keywords, and description last, with a stable manifest-order tie-break.

**Verification.** `apps.rs` has a regression test that asserts Files is the
first result for `files`; the QEMU launcher check opens the filtered app and
asserts `focusapp=4` (Files); `launcher-filter.png` shows the filtered list.

## 2026-12-11 - A suspected page-pixel leak outside the launcher window was a false alarm

**Symptom.** In the downscaled `launcher-filter.png`, terminal text seemed to
appear at the screen edges outside the window. A full-frame clear did not
remove it.

**Root cause.** None in the compositor. A 2x pixel crop of the exact region
showed the window border and glyphs only inside the window; the "fragments"
were the leftmost glyph columns of the window page, misread in the downscaled
view.

**Fix.** No clipping change was needed. The full-screen dim was removed because
the opaque launcher panel does not need it; that also removes a per-frame
pixel loop.

**Verification.** `crop.py`-style 2x crops of `launcher-filter.png` and
`focus-terminal.png`; unit tests for the clip rectangle in `raster.rs`; the
frame clear in `desktop.rs`.

**Prevention.** Do not diagnose pixel bugs from a scaled screenshot; crop the
raw PNG at 1:1 or 2x first.

## 2026-12-11 - The ISO guard rejected a valid ISO and selected the fallback

**Symptom.** `make image` printed `warning: grub-mkrescue did not produce a
bootable El Torito ISO`, then rebuilt the same kernel with the fallback. The
`grub-mkrescue` ISO itself contained a valid `Boot record  : El Torito , MBR ...`
line (two spaces before the colon, a space before the comma). The fallback image
still booted, so the failure looked harmless.

**Root cause.** `iso_has_el_torito` matched each report line with the `case`
pattern `"Boot record"*"El Torito"`. A `case` pattern must match the whole line,
and the real report line continues with `, MBR protective-msdos-label ...`.
The pattern therefore accepted only a line that ended exactly at `El Torito`,
which `xorriso` does not emit for a hybrid BIOS image. The fallback was
selected even when the primary path was correct.

**Fix.** The pattern is now `"Boot record"*"El Torito"*`, so the whole report
line is covered without weakening the requirement for both strings on the same
line. `build-iso.sh` also passes `-d "$GRUB_MODULE_DIR"` to `grub-mkrescue`, so
a relocated GRUB prefix works.

**Verification.**

- `make image` -> `GRUB path: grub-mkrescue`, El Torito present, 3,055,616 bytes.
- `python3 os/scripts/qemu-test.py --iso` -> 35 checks passed.
- `./os/scripts/test-iso-guard.sh` -> the data-only ISO is still rejected.
- Forced fallback -> `grub-mkimage+xorriso`, 35 checks passed.

**Prevention.** The guard test covers rejection; the ISO QEMU suite is the
positive test that a real image still boots. Keep both. A guard change must
show a real `grub-mkrescue` build and a boot, not only a structural check.

## 2026-12-11 - Extracted QEMU failed on its module and BIOS paths

**Symptom.** The raw boot failed with
`qemu-system-x86_64: fatal: could not load module for type 'tcg-accel-ops'`.
After that was addressed it failed with
`qemu: could not load PC BIOS 'bios-256k.bin'`.

**Root cause.** Ubuntu's QEMU is compiled with `/usr/lib/x86_64-linux-gnu/qemu`
for modules and `/usr/share/qemu` for firmware. Extracting the package under
`os/.tools/` does not relocate those compiled paths. SeaBIOS and iPXE blobs also
live in separate packages, not in the QEMU data directory.

**Fix.** `fetch-tools.py` writes `QEMU_MODULE_DIR` into the generated
`os/.tools/env.sh`, copies SeaBIOS and iPXE blobs into the extracted QEMU data
directory, and `qemu-test.py` passes `-L <prefix>/usr/share/qemu` when it uses the
workspace QEMU.

**Verification.** A raw boot reached `AURORA OS: kernel ready`. The ELF, primary
ISO, and forced fallback suites then passed 35 checks each.

## 2026-12-11 - Rootless sandbox had no Rust, GRUB, xorriso, or QEMU

**Symptom.** The workshop container has no `sudo` and no image or emulator
tools. `make image` and the QEMU suites could not run, so a local green result
would have been a claim without evidence.

**Root cause.** The container is a minimal Ubuntu 24.04 user environment; the
system package path requires root and is not available.

**Fix.** `os/scripts/fetch-tools.sh` and `fetch-tools.py` resolve the Ubuntu
noble packages, verify SHA-256, and extract GRUB, xorriso, and QEMU under the
ignored `os/.tools/` prefix. `build-iso.sh`, `test-iso-guard.sh`, and
`qemu-test.py` auto-detect that prefix. `QEMU_MODULE_DIR` and a merged QEMU
data directory make the relocated QEMU binary load its modules, SeaBIOS, and
VGA BIOS. CI still uses `apt` and does not use this fallback.

**Verification.** All local commands in `docs/CI.md` ran with the extracted
prefix, including the real `grub-mkrescue` path and 35 QEMU checks per image.

**Prevention.** Do not claim a boot test from source inspection. If the host
lacks a tool, fetch it into the workspace and record the exact path and result.
