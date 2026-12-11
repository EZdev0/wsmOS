# Current status

**Milestone 0.2 - merged desktop.** Updated 11 December 2026.

The repository builds a Rust x86_64 kernel, a GRUB BIOS ISO, and a Rust
WebAssembly C-ABI module. QEMU boots the direct Multiboot ELF, the real
`grub-mkrescue` ISO, and the forced `grub-mkimage` + `xorriso` fallback. The
desktop is now a floating window session with a launcher and themes, and the
shared core is published as a self-contained WebAssembly preview.

- Repository: <https://github.com/EZdev0/wsmOS>
- Preview: <https://ezdev0.github.io/wsmOS/preview/>
- CI: [`.github/workflows/ci.yml`](../.github/workflows/ci.yml)
- Local checks: [testing matrix](TESTING.md)
- Boot instructions: [booting](BOOTING.md)
- Merge evidence: [merge record](MERGE.md), [audit](AUDIT.md)
- CI evidence and limitations: [CI record](CI.md)
- Fixed incidents: [error ledger](ERRORS_AND_FIXES.md)

## Build and boot

```sh
make tools     # rootless containers only; no-op when host tools exist
make image     # real grub-mkrescue path, validated El Torito record
make qemu-test # direct ELF boot, 48 checks
make qemu-iso  # GRUB ISO boot, 48 checks
make verify    # one gate: checks, tests, WASM, both boots, fallback
make preview   # rebuild docs/preview/aurora.wasm and smoke-test the copy
make preview-browser # drive the preview host in Chromium (Playwright)
```

## What the current milestone covers

- Multiboot 1 entry, long mode, IDT, PIC/PIT, PS/2 keyboard, serial, and a
  QEMU/Bochs linear framebuffer.
- A Rust software compositor with a floating window manager
  (`wm.rs`), a ranked app launcher (`apps.rs`), and themes (`theme.rs`).
- Ten reachable applications: Overview, Browser, Terminal, Files, Monitor,
  Render Lab, Editor, Settings, Calculator, Documents, all sharing one `Os`
  state. Seven of them have desktop icons; the dock keeps the original six.
- A terminal with history, line kill, Tab completion, and bounded scrollback;
  `tree`, `stat`, `storage`, `theme`, `bookmark`, and `bookmarks` shell commands.
- A bounded HTML/CSS renderer, an in-memory VFS, and a scheduler model in the
  shared `no_std` core.
- 120 host unit tests, 19 host integration tests, 38 Wasmtime ABI checks, 15
  preview browser checks, and 48 QEMU checks for each of the ELF, primary ISO,
  and fallback ISO paths.
- A self-contained WebAssembly desktop with wallpaper, icons, a clock, a dock,
  floating windows, seven usable apps, persistence, pointer and touch input;
  the committed module is re-tested by CI against the current ABI.
- `make verify` runs the whole local gate and restores the primary image.

## Evidence

The local gate and the newest GitHub Actions runs are recorded in
[the CI record](CI.md) with run ids and job ids. The current test and gate
numbers are in [the testing matrix](TESTING.md). Screenshots under
`docs/images/` are produced by the commands named in that file.

## Preview hosting

The repository is public and GitHub Pages serves the site from `main` plus
`/docs`. The live pages are `https://ezdev0.github.io/wsmOS/` and
`https://ezdev0.github.io/wsmOS/preview/`. The site entry is `docs/index.html`;
the preview is `docs/preview/index.html`. If the repository becomes private
again, Pages stops unless the plan includes private Pages.

## Next milestone

Add pointer input to the bare-metal kernel (the browser session already has
pointer and touch input), then a block device and a persistent filesystem with
power-loss tests. After that, a VirtIO network path.

## Out of scope

The kernel is a single-privilege ring-0 prototype. It has no process isolation,
no persistent disk, no PS/2 mouse driver, no NIC or network stack, no UEFI
boot, no SMP, and no general-purpose browser compatibility. The preview host is
one local script that copies the Rust framebuffer and forwards input; it is not
a JavaScript desktop and does not run the kernel.
