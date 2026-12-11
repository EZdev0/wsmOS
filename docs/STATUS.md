# Current status

**Milestone 0.1 - bootable Rust prototype.** Updated 11 December 2026.

The repository builds a Rust x86_64 kernel, a GRUB BIOS ISO, and a Rust
WebAssembly C-ABI module. QEMU boots the direct Multiboot ELF, the real
`grub-mkrescue` ISO, and the forced `grub-mkimage` + `xorriso` fallback.

- Repository: <https://github.com/EZdev0/wsmOS>
- CI: [`.github/workflows/ci.yml`](../.github/workflows/ci.yml)
- Local checks: [testing matrix](TESTING.md)
- Boot instructions: [booting](BOOTING.md)
- CI evidence and limitations: [CI record](CI.md)
- Fixed incidents: [error ledger](ERRORS_AND_FIXES.md)

## Build and boot

```sh
make tools     # rootless containers only; no-op when host tools exist
make image     # real grub-mkrescue path, validated El Torito record
make qemu-test # direct ELF boot, 35 checks
make qemu-iso  # GRUB ISO boot, 35 checks
make verify    # one gate: checks, tests, WASM, both boots, fallback
```

## What the current milestone covers

- Multiboot 1 entry, long mode, IDT, PIC/PIT, PS/2 keyboard, serial, and a
  QEMU/Bochs linear framebuffer.
- A Rust software compositor, terminal, in-memory VFS, scheduler model, shell,
  and a bounded HTML/CSS renderer in the shared `no_std` core.
- 78 host unit tests, 19 host integration tests, 27 Wasmtime ABI checks, and
  35 QEMU checks for each of the ELF, primary ISO, and fallback ISO paths.
- `make verify` runs the whole local gate and restores the primary image. A
  real QEMU screen session is in
  [the test evidence](TESTING.md#qemu-screen-session-evidence).
- GitHub Actions: the last verified runs before this change are `main`
  `48862214000` (commit `a4d8a80`) and `feat/aurora-os` `48859929374`
  (commit `71c3624`); both are green. Both the
  verification job and the QEMU boot job passed, including the required real
  `grub-mkrescue` image and all three boot paths. See [the CI record](CI.md).

## Next milestone

Add pointer input (mouse focus and window selection), then a block device and a
persistent filesystem with power-loss tests. After that, a VirtIO network path.

## Out of scope

The kernel is a single-privilege ring-0 prototype. It has no process isolation,
no persistent disk, no mouse, no NIC or network stack, no UEFI boot, no SMP, and
no general-purpose browser compatibility. It does not ship a JavaScript runtime
or a browser host for the WebAssembly module.
