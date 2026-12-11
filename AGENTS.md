# Agent and contributor instructions

This repository builds **wsmOS Aurora**, an experimental Rust-first x86_64 operating system. These rules are binding for code changes in this repository.

## Product boundary

- Keep the OS runtime and build/test source Rust-first. Do not add JavaScript or TypeScript sources, a Node package, a React/Next.js shell, or a hidden web-host dependency. Python and shell are allowed for repository checks, build orchestration, and QEMU automation.
- The `wasm32-unknown-unknown` crate is a host-neutral Rust module with a C ABI. Do not describe it as a complete browser desktop: a web page still needs a host runtime, and none is included here.
- Be precise about what is real. The kernel has one privilege level, a bootstrap identity map, an in-memory VFS, and QEMU/Bochs-oriented hardware support. Do not call the scheduler's tasks isolated user processes, the VFS persistent storage, or the document engine a standards-complete web browser.
- The GRUB/QEMU loader is an external boot stage. The Rust project owns its kernel entry and long-mode bootstrap, not a firmware/UEFI implementation.

## Architecture map

- `os/crates/aurora/` is the `no_std + alloc` shared core. It owns the URL/HTTP, HTML/CSS, layout, raster, desktop compositor, VFS, scheduler model, and shell logic. Preserve `#![forbid(unsafe_code)]` in this crate.
- `os/crates/aurora-kernel/` owns the x86_64 kernel. `boot.rs` contains the Multiboot/long-mode assembly; `arch.rs` is the port-I/O, interrupt, timer, PCI, serial, and Bochs-VBE boundary; `main.rs` owns the kernel loop and hardware-backed UI integration.
- `os/crates/aurora-wasm/` exports the shared core through a raw C ABI. Treat every pointer and length as an ABI boundary; validate inputs where practical and keep the host interface minimal.
- `os/scripts/` contains build and QEMU tooling. `os/tests/wasm_smoke.py` executes the compiled module with Wasmtime.
- `docs/` is the project source of truth for architecture, boot instructions, tests, boundaries, and roadmap.

## Change discipline

1. Read the relevant code and documentation before editing. For kernel or renderer changes, inspect `docs/ARCHITECTURE.md`, `docs/BOOTING.md`, and `docs/TESTING.md`.
2. Maintain documentation with every behavior or architecture change. Update the README for user-visible changes and the roadmap when scope or priorities change.
3. Add a deterministic Rust unit/integration test for core logic. For hardware-visible behavior, update the QEMU boot harness as well. Do not replace measured checks with hard-coded success output.
4. Keep kernel `unsafe` limited to hardware/ABI obligations. Explain the invariant at each new unsafe boundary. Do not introduce `unsafe` into the shared core.
5. Keep allocations and lengthy work out of interrupt handlers. If an interrupt path, lock order, allocator, or context switch changes, document the invariant and add a focused QEMU check.
6. Keep all paths and generated artifacts reproducible. Do not commit `os/target/`, `os/dist/`, compiler output, or screenshots unless explicitly requested.
7. Validate workflow/configuration edits with `python scripts/check_repo.py`; it parses all tracked TOML/YAML, checks local Markdown links, and enforces the JavaScript/TypeScript source ban.
8. Do not claim a check passed unless it actually ran. If the required Rust/QEMU tools are absent, record that limitation and rely on CI for those gates rather than simulating their output.

## Standard commands

```sh
python -m pip install -r tools/requirements.txt
python scripts/check_repo.py
cargo test --manifest-path os/Cargo.toml -p aurora
cargo clippy --manifest-path os/Cargo.toml -p aurora --all-targets
cargo clippy --manifest-path os/Cargo.toml -p aurora-wasm --target wasm32-unknown-unknown
cargo clippy --manifest-path os/Cargo.toml -p aurora-kernel --target x86_64-unknown-none
make wasm
make image
make qemu-test
make qemu-iso
```

Use `cargo fmt --manifest-path os/Cargo.toml --all` when editing Rust. The imported seed code was not uniformly formatted when supplied; do not claim a full-tree format check is enforced until it has been run and the baseline is clean.
