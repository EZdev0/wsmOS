# Errors and fixes

Each entry records a real failure, its root cause, the fix, and the check that
proves the fix. Dates are Europe/Berlin.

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
