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
```

## What the current milestone covers

- Multiboot 1 entry, long mode, IDT, PIC/PIT, PS/2 keyboard, serial, and a
  QEMU/Bochs linear framebuffer.
- A Rust software compositor with a floating window manager
  (`wm.rs`), a ranked app launcher (`apps.rs`), and themes (`theme.rs`).
- Six reachable applications: Overview, Browser, Terminal, Files, Monitor,
  Render Lab, all sharing one `Os` state.
- A terminal with history, line kill, Tab completion, and bounded scrollback;
  `tree`, `stat`, `storage`, `theme`, `bookmark`, and `bookmarks` shell commands.
- A bounded HTML/CSS renderer, an in-memory VFS, and a scheduler model in the
  shared `no_std` core.
- 105 host unit tests, 19 host integration tests, 27 Wasmtime ABI checks, and
  48 QEMU checks for each of the ELF, primary ISO, and fallback ISO paths.
- A self-contained WebAssembly preview with terminal, files, persistence, and
  the Rust renderer; the committed module is re-tested by CI against the
  current ABI.
- `make verify` runs the whole local gate and restores the primary image.

## Evidence

The local gate and the newest GitHub Actions runs are recorded in
[the CI record](CI.md) with run ids and job ids. The current test and gate
numbers are in [the testing matrix](TESTING.md). Screenshots under
`docs/images/` are produced by the commands named in that file.

## Preview hosting

The self-contained preview is committed under `docs/preview/` and works when
served from the repository. GitHub Pages is **not enabled**: the integration
returned `Your current plan does not support GitHub Pages for this repository.`
The repository is private and the organization plan does not include Pages for
private repositories. To publish it:

1. GitHub -> repository **Settings** -> **General** -> **Danger Zone** ->
   **Change repository visibility** -> **Public** (or upgrade the organization
   plan to one with private Pages).
2. **Settings** -> **Pages** -> **Build and deployment** -> Source
   **Deploy from a branch** -> branch `main`, folder `/docs` -> **Save**.

The site entry is `docs/index.html`; the preview is `docs/preview/index.html`.

## Next milestone

Add pointer input (mouse focus and window selection), then a block device and a
persistent filesystem with power-loss tests. After that, a VirtIO network path.

## Out of scope

The kernel is a single-privilege ring-0 prototype. It has no process isolation,
no persistent disk, no mouse, no NIC or network stack, no UEFI boot, no SMP, and
no general-purpose browser compatibility. The preview host is one local script
that calls the WebAssembly ABI; it is not a JavaScript desktop and does not run
the kernel.
