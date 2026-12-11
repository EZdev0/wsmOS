# wsmOS Aurora

**An experimental x86_64 operating system and software renderer written in Rust.** The bare-metal kernel boots through Multiboot, enters long mode, programs its own interrupt and timer paths, schedules ring-0 kernel threads, and paints a desktop and HTML/CSS documents into a linear framebuffer.

> **Scope, honestly:** this is an early hobby/learning OS, not a secure general-purpose system. It currently has one privilege level, a bootstrap identity map, an in-memory VFS, legacy PIC/PIT input, a QEMU/Bochs framebuffer path, and no persistent disk, mouse, network driver, or process isolation. See [the roadmap](docs/ROADMAP.md).

## Rust-only runtime

The kernel, desktop compositor, browser/document engine, shell, VFS, scheduler model, WebAssembly ABI, and renderer are Rust. The small x86_64 bootstrap is inline assembly inside the Rust kernel crate. Repository tooling and QEMU automation are Python and shell. **There are no JavaScript or TypeScript runtime sources.**

The `wasm32-unknown-unknown` build compiles the shared Rust core into a host-neutral WebAssembly module with a C ABI. A browser still requires a host runtime to load and display a WASM module; this repository does not hide one behind a JavaScript website. The real desktop runs in the freestanding kernel and can be previewed in QEMU.

## What is implemented

- Multiboot 1 kernel entry and an x86_64 long-mode transition.
- IDT, legacy PIC remapping, PIT timer, serial console, PS/2 keyboard IRQ, and QEMU/Bochs VBE linear framebuffer.
- Timer-driven ring-0 kernel-thread switching in QEMU.
- A small `no_std + alloc` Rust core: URL and HTTP parsing, HTML tree building, CSS parsing/cascade, block/inline/list/table layout, bitmap text, software rasterization, an in-memory VFS, and shell commands.
- A Rust desktop compositor with a moving integer-only aurora backdrop, desktop chrome, app dock, keyboard workspace shortcuts, and a viewport for the same Rust HTML/CSS renderer.
- A Rust WebAssembly C-ABI build, executed by the Python smoke harness through Wasmtime.
- Unit/integration tests, Python repository/YAML checks, a bootable GRUB ISO build, and direct ELF/ISO QEMU boot tests in CI.

## Quick start

Requirements: stable Rust, `rustup`, Python 3.11+, and a host with the tools listed in [Booting](docs/BOOTING.md). CI installs the freestanding targets, Wasmtime, GRUB, and QEMU explicitly.

```sh
rustup target add x86_64-unknown-none wasm32-unknown-unknown
python -m pip install -r tools/requirements.txt

make check       # docs, Markdown links, TOML, YAML, and Rust-only source checks
make test        # no_std core unit and integration tests
make clippy      # Clippy for host, WASM, and kernel targets
make wasm        # build os/dist/aurora.wasm and run its ABI under Wasmtime
make kernel      # build os/dist/aurora-kernel.elf
make image       # build os/dist/aurora.iso (requires GRUB and xorriso)
make qemu-test   # direct Multiboot ELF boot tests
make qemu-iso    # GRUB ISO boot tests
```

To boot interactively after building the ISO:

```sh
qemu-system-x86_64 -cdrom os/dist/aurora.iso -m 128 -serial stdio
```

See [keyboard controls and boot diagnostics](docs/BOOTING.md) and the [test matrix](docs/TESTING.md).

## Workspaces / controls

| Key | Workspace | Purpose |
| --- | --- | --- |
| `1` | Overview | Welcome screen and system scope |
| `2` | Browser | Offline home page rendered by the Rust engine |
| `3` | Terminal | Shell reference; the interactive shell is on COM1 |
| `4` | Files | Current in-memory VFS root |
| `5` | Monitor | Kernel thread, timer, memory-model, and display counters |
| `6` | Render Lab | HTML/CSS layout and raster test page |
| Arrow / Page Up / Page Down | Current page | Scroll the document |

The serial shell is connected to QEMU's `-serial stdio` and accepts commands such as `help`, `ls /`, `cat /etc/os-release`, `ps`, `free`, `kinfo`, and `poweroff`. The files and processes shown by the shared core must not be confused with isolated user processes or on-disk storage.

## Repository map

```text
AGENTS.md                    Contribution and agent rules
.github/workflows/ci.yml     Python, Rust, WASM, ISO, and QEMU CI
scripts/check_repo.py        Repo/docs/TOML/YAML/language-scope checker
docs/                        Architecture, boot, testing, research, roadmap
os/crates/aurora/            no_std core, browser engine, compositor, VFS, shell
os/crates/aurora-kernel/     x86_64 kernel, boot path, hardware, framebuffer UI
os/crates/aurora-wasm/       Rust-only WebAssembly C ABI
os/scripts/                  Kernel, WASM, ISO builders and QEMU harness
os/tests/wasm_smoke.py       Execute the real WASM ABI with Wasmtime
```

Generated files under `os/target/` and `os/dist/` are intentionally ignored by Git. Read [the reference review](docs/REFERENCE_REVIEW.md) for how the supplied ZIP projects and selected 2026 OS/runtime research informed this Rust-first direction.

## License

The repository's top-level license is GPL-3.0. The selected Rust seed's README and Cargo manifests declared MIT; the corresponding crate metadata is preserved. See [the reference review](docs/REFERENCE_REVIEW.md) for the supplied-archive provenance and the license caveat.
