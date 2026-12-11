# Testing and continuous integration

The checks are layered so shared algorithms, the real WebAssembly ABI, and the bare-metal boot paths have separate evidence. Run them from the repository root.

## Local commands

| Command | Coverage | Requirements |
| --- | --- | --- |
| `python scripts/check_repo.py` | Required docs, Markdown links, TOML, YAML syntax, and JavaScript/TypeScript source ban | Python 3.11+, PyYAML |
| `cargo test --manifest-path os/Cargo.toml -p aurora` | `no_std` core unit tests and HTML/CSS/layout/raster integration tests | Rust stable |
| `make clippy` | Shared core, WASM target, and kernel target | Rust targets installed |
| `make wasm` | Compiles the Rust module and runs the C ABI smoke suite against the actual `.wasm` | Rust WASM target, Python Wasmtime |
| `make kernel` | Builds the freestanding kernel ELF image | Rust kernel target, `objcopy` |
| `make image` | Builds the GRUB BIOS ISO and checks the Multiboot image when `grub-file` is present | Kernel tools and `xorriso` |
| `make qemu-test` | Direct Multiboot boot, COM1 shell, scheduler progress, VFS operations, keyboard IRQ, and framebuffer output | Kernel image, QEMU |
| `make qemu-iso` | The same smoke checks, booting the generated GRUB ISO | ISO, QEMU |

## What is asserted

- **Core tests** cover URL resolution, HTTP parsing, malformed/hostile HTML and CSS, style/layout behavior, framebuffer clipping and color conversion, desktop viewport/composition, VFS operations/snapshots, shell behavior, and scheduler accounting.
- **Wasmtime smoke tests** call exported version, shell, VFS, URL, HTTP, browser-layout, pixel-render, link-hit-test, and history functions. They inspect results from the compiled module rather than a mock or a hand-written WAT substitute.
- **QEMU tests** read the real serial console, issue shell commands, verify timer ticks and both worker counters advance, exercise the in-memory VFS, inject keyboard events, and compare framebuffer screendumps. The same flow can boot either the direct ELF or the GRUB ISO.
- **Repository checks** parse every project TOML and YAML file, check local Markdown links/newlines, require core docs, and fail if JavaScript/TypeScript source files or a root Node package appear.

## CI workflow

`.github/workflows/ci.yml` runs the repository checks, Python bytecode compilation, Rust core tests, target-aware Clippy, WebAssembly build and Wasmtime smoke tests, then installs GRUB/QEMU tooling and boots both image paths. The `.iso`, `.elf`, and `.wasm` artifacts are uploaded only after the workflow succeeds.

Clippy currently surfaces warnings without treating every legacy lint as an error. Promote the workspace to a deny-warnings policy after the imported seed baseline has been cleaned and verified with the actual toolchain. CI does not currently enforce a full-tree rustfmt check; see `AGENTS.md` before changing that policy.

## Reporting results honestly

A source checkout alone does not prove a kernel boots. Record the exact command, target, QEMU version, and serial log when reporting a hardware/QEMU result. If Rust, Wasmtime, GRUB, or QEMU is unavailable, say which layer was not run; do not substitute a generated success message for a test.
