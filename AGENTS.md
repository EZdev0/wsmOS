# Agent and contributor instructions

This repository builds **wsmOS Aurora**, an experimental Rust-first x86_64 operating system. These rules are binding for code changes in this repository.

## Product boundary

- Keep the OS runtime and build/test source Rust-first. Do not add JavaScript or TypeScript sources, a Node package, a React/Next.js shell, or a hidden web-host dependency. Python and shell are allowed for repository checks, build orchestration, and QEMU automation.
- The single JavaScript source exception is `docs/preview/host.js`: browser glue that calls the WebAssembly C ABI for the published preview page. It must stay one file, make no third-party request, and hold no OS logic. `scripts/check_repo.py` enforces that boundary; do not add a second script, a bundler, or a package manager. HTML test pages under `docs/preview/fixtures/` may contain inline page scripts as engine input; they are fixtures, not host code.
- The `wasm32-unknown-unknown` crate is a host-neutral Rust module with a C ABI. The preview runs the shared desktop session (compositor, window manager, apps, shell) in a browser; the host only copies the framebuffer and forwards input. It does not boot the kernel, and the kernel screenshots remain the evidence for the hardware path.
- Be precise about what is real. The kernel has one privilege level, a bootstrap identity map, an in-memory VFS, and QEMU/Bochs-oriented hardware support. Do not call the scheduler's tasks isolated user processes, the VFS persistent storage, or the document engine a standards-complete web browser.
- The GRUB/QEMU loader is an external boot stage. The Rust project owns its kernel entry and long-mode bootstrap, not a firmware/UEFI implementation.

## Architecture map

- `os/crates/aurora/` is the `no_std + alloc` shared core. It owns the URL/HTTP, HTML/CSS, layout, raster, desktop compositor, keyboard decoding, terminal model, VFS, scheduler model, and shell logic. Preserve `#![forbid(unsafe_code)]` in this crate.
- `os/crates/aurora/src/desktop_session.rs` owns the interactive session shared by the browser target: window input, app pages, and the one `Os`. Keep UI painting in Rust; do not add HTML chrome, a second desktop, or host-side app drawing.
- `os/crates/aurora-kernel/` owns the x86_64 kernel. `boot.rs` contains the Multiboot/long-mode assembly; `arch.rs` is the port-I/O, interrupt, timer, PCI, serial, and Bochs-VBE boundary; `main.rs` owns the kernel loop, graphical terminal, and hardware-backed UI integration.
- `os/crates/aurora-wasm/` exports the shared core through a raw C ABI. Treat every pointer and length as an ABI boundary; validate inputs where practical and keep the host interface minimal.
- `os/scripts/` contains build and QEMU tooling. `build-iso.sh` supports both the host `grub-mkrescue` path and a self-contained `grub-mkimage` + `xorriso` fallback; every image must pass its El Torito guard. `fetch-tools.sh` extracts a rootless GRUB/xorriso/QEMU prefix under the ignored `os/.tools/`. `os/tests/wasm_smoke.py` executes the compiled module with Wasmtime.
- `docs/` is the project source of truth for architecture, boot instructions, tests, boundaries, and roadmap.

## Change discipline

1. Read the relevant code and documentation before editing. For kernel or renderer changes, inspect `docs/ARCHITECTURE.md`, `docs/BOOTING.md`, and `docs/TESTING.md`.
2. Maintain documentation with every behavior or architecture change. Update the README for user-visible changes and the roadmap when scope or priorities change.
3. Add a deterministic Rust unit/integration test for core logic. For hardware-visible behavior, update the QEMU boot harness as well. Do not replace measured checks with hard-coded success output.
4. Keep kernel `unsafe` limited to hardware/ABI obligations. Explain the invariant at each new unsafe boundary. Do not introduce `unsafe` into the shared core.
5. Keep allocations and lengthy work out of interrupt handlers. If an interrupt path, lock order, allocator, or context switch changes, document the invariant and add a focused QEMU check.
6. Keep all paths and generated artifacts reproducible. Do not commit `os/target/`, `os/dist/`, compiler output, or screenshots unless explicitly requested.
7. Validate workflow/configuration edits with `python scripts/check_repo.py`; it parses all tracked TOML/YAML (rejecting duplicate keys and invalid workflow jobs/action pins), syntax-checks bash and Python, checks local Markdown links, and enforces the JavaScript/TypeScript source ban.
8. Do not claim a check passed unless it actually ran. If the required Rust/QEMU tools are absent, record that limitation and rely on CI for those gates rather than simulating their output.
9. Keep the terminal model and its page composition in the shared `aurora` core where possible; the kernel provides hardware input and the system commands it alone owns (`kinfo`, `poweroff`). Add host tests for new terminal behavior.
10. Do not bypass or weaken the ISO El Torito guard, and do not report an image as buildable from structure alone. Run the ISO QEMU suite after changing the builder; if the host `grub-mkrescue` is relocated or broken, exercise the self-contained fallback. The guard must match a complete `xorriso` report line, not a prefix of it; the MBR details follow `El Torito` on hybrid BIOS images.
11. Use the real `grub-mkrescue` path when it is available. Pass `-d "$GRUB_MODULE_DIR"` so a relocated GRUB prefix works. The rootless `os/.tools/` prefix is generated and ignored; do not commit it. CI installs the same tools with `apt` and must not depend on `os/.tools/`.

## Standard commands

```sh
python -m pip install -r tools/requirements.txt
python scripts/check_repo.py
make tools
cargo fmt --manifest-path os/Cargo.toml --all -- --check
cargo test --manifest-path os/Cargo.toml -p aurora
cargo clippy --manifest-path os/Cargo.toml -p aurora --all-targets -- -D warnings
cargo clippy --manifest-path os/Cargo.toml -p aurora-wasm --target wasm32-unknown-unknown -- -D warnings
cargo clippy --manifest-path os/Cargo.toml -p aurora-kernel --target x86_64-unknown-none -- -D warnings
python3 os/tests/preview_browser.py  # after Playwright/Chromium install
make wasm
make preview    # copies aurora.wasm to docs/preview and smoke-tests it
make preview-browser # drives the preview host in Chromium (Playwright)
make image
make qemu-test
make qemu-iso
make verify     # full local gate in CI order; restores the primary image
```

Run `cargo fmt --manifest-path os/Cargo.toml --all` when editing Rust. The tree is formatted and CI enforces `cargo fmt --check`, so a formatting diff fails the gate.
