# Roadmap

This roadmap separates current evidence from future goals. A checked box means code and a repeatable test path exist; it does not imply production hardening.

## Current bring-up

- [x] Rust `no_std + alloc` core shared by x86_64 and WebAssembly targets.
- [x] Multiboot 1 entry and x86_64 long-mode bootstrap for QEMU/GRUB.
- [x] Serial console, IDT, legacy PIC/PIT, PS/2 keyboard IRQ queue, and QEMU/Bochs VBE framebuffer path.
- [x] Timer-driven ring-0 kernel-thread switching exercised by the QEMU harness.
- [x] Rust software compositor and shared HTML/CSS/layout/raster engine, with a keyboard-controlled floating desktop.
- [x] Floating window manager (`wm.rs`): focus, z-order, minimize, close, maximize, move, resize, cycle, bounds clamp.
- [x] Ranked app launcher (`Ctrl+K`), theme system, animated boot screen, glass dock, and launcher motion.
- [x] Set-1 keyboard decoder and an in-desktop terminal that runs the shared Rust shell (typed input, scrollback, history, completion, command output).
- [x] In-memory VFS, files view, `tree`/`stat`/`storage`, URL/HTTP parsing, and raw C-ABI WebAssembly build.
- [x] Self-contained WebAssembly preview with terminal, files, browser-local persistence, and the Rust renderer; CI re-tests the committed module.
- [x] Unit/integration, Wasmtime ABI, repository, ISO-build, and QEMU boot checks wired into CI.

## Next: correctness and kernel invariants

- [x] Run the entire build/test pipeline on CI and fix every compile, lint, image, or boot failure before calling the seed port stable. Feature-branch run 48858682289 is green; the main run is recorded in the Actions tab.
- [ ] Audit the context-switch ABI, interrupt stack alignment, exception error-code frames, and scheduler lock behavior with dedicated tests and written invariants.
- [ ] Replace the legacy PIC/PIT path with an APIC-based interrupt/timer abstraction while retaining a QEMU test backend.
- [ ] Establish a physical memory map from boot information; make page/frame ownership and MMIO mapping explicit rather than treating the shared allocator as a complete VM manager.
- [x] Add keyboard layout decoding and a genuinely interactive on-screen terminal.
- [x] Split window management, the app manifest/launcher, and themes into testable core modules (`wm.rs`, `apps.rs`, `theme.rs`) with host tests.
- [ ] Add mouse input: pointer focus, click-to-raise, drag, and pointer resize. The current window manager is keyboard-driven only.
- [ ] Add dirty-region redraw; the current compositor repaints the full frame.

## Next: storage and isolation

- [ ] Add a block-device abstraction and a persistent, crash-aware filesystem with power-loss tests.
- [ ] Design a syscall ABI, ring-3 transition, per-process page tables, and untrusted process loader before claiming process isolation.
- [ ] Move drivers/services behind a documented boundary. Evaluate a microkernel or message-passing design only after the monolithic prototype has stable resource ownership and regression tests.
- [ ] Add a clear threat model for untrusted WebAssembly modules; raw C ABI pointers are not a security boundary.

## Later: connectivity and platform

- [ ] Add a VirtIO network/block/input driver path for QEMU and a documented hardware support matrix.
- [ ] Connect the existing Rust HTTP/document renderer to a real network stack only after DNS/IP, transport, TLS, and resource-limit designs are independently tested.
- [ ] Add UEFI boot, SMP bring-up, ACPI power management, and broader device discovery.
- [x] Ship one explicit WebAssembly host (`docs/preview/host.js`) for the published preview, with no network and no second implementation.
- [ ] Evaluate WebAssembly Component Model/WASI interfaces for portable user components when the toolchain/runtime target is concrete. Keep kernel capabilities explicit.

## Exit criteria for a milestone

Each milestone needs: a written invariant/threat boundary, implementation docs, automated unit coverage, a QEMU or image-level test where applicable, and a CI run with an attached log or artifact. Roadmap entries must not be marked complete merely because a UI screen or simulation exists.
