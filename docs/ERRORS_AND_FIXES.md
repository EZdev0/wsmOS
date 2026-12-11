# Errors and fixes

Each entry records a real failure, its root cause, the fix, and the check that
proves the fix. Dates are Europe/Berlin.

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
