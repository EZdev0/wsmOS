# Booting and local development

wsmOS Aurora is an experimental kernel intended to be booted in QEMU first. Do not write the generated image to a physical disk: it is a BIOS-oriented development image without a production installer or hardware-safety guarantees.

## Requirements

- Stable Rust with the `x86_64-unknown-none` and `wasm32-unknown-unknown` targets.
- Python 3.11+ and the packages in `tools/requirements.txt` for the repository checker and Wasmtime smoke test.
- `objcopy` (from GNU binutils) for the Multiboot ELF container.
- `qemu-system-x86_64` for boot tests and interactive use.
- `grub-mkrescue`, `grub-file`, and `xorriso` for the optional BIOS ISO image.

On Debian/Ubuntu, the image/emulator tools can be installed with:

```sh
sudo apt-get install binutils grub-common grub-pc-bin qemu-system-x86 xorriso
```

Set up the Rust targets and Python tooling:

```sh
rustup target add x86_64-unknown-none wasm32-unknown-unknown
python -m pip install -r tools/requirements.txt
```

## Build and boot the kernel ELF directly

```sh
make kernel
qemu-system-x86_64 -kernel os/dist/aurora-kernel.elf -m 128 -serial stdio
```

The direct QEMU loader uses the Multiboot header in the generated kernel image. `make qemu-test` runs the automated serial, scheduler, VFS, keyboard, and framebuffer checks against this path.

## Build and boot the GRUB ISO

```sh
make image
qemu-system-x86_64 -cdrom os/dist/aurora.iso -m 128 -serial stdio
```

The ISO uses GRUB's BIOS Multiboot command. UEFI boot is not implemented. `make qemu-iso` runs the automated test suite against the ISO path rather than the direct kernel loader.

## Interactive controls

- `1` through `6`: switch between Overview, Browser, Terminal, Files, Monitor, and Render Lab.
- Arrow keys: scroll by a small increment.
- Page Up / Page Down: scroll by a larger increment.
- QEMU serial input: interact with the COM1 shell (`help`, `ls`, `cat`, `ps`, `free`, `kinfo`, `poweroff`).

The on-screen Terminal page is a help/reference view. The live shell currently uses the serial console; the UI does not pretend to provide a graphical terminal input path.

## Build WebAssembly

```sh
make wasm
```

This builds `os/dist/aurora.wasm` from the Rust C-ABI crate and executes it with Wasmtime via `os/tests/wasm_smoke.py`. The artifact has no JavaScript loader in this repository. To embed it elsewhere, that host must explicitly provide the memory, lifecycle, and UI/network capabilities it wants to expose.

## Troubleshooting

- `target may not be installed`: run `rustup target add x86_64-unknown-none wasm32-unknown-unknown`.
- `objcopy is required`: install GNU binutils and ensure the correct `objcopy` is on `PATH`.
- `grub-mkrescue` or `xorriso` missing: install GRUB PC utilities and xorriso, or use the direct ELF path.
- No framebuffer message or a blank display: use QEMU's standard VGA device; the current display driver specifically probes the Bochs/QEMU VBE PCI device.
- QEMU exits on a guest fault: preserve the serial log. The kernel reports the exception vector, error value, instruction pointer, and page-fault address where applicable.
- The ISO does not boot: first run `grub-file --is-x86-multiboot os/dist/aurora-kernel.elf`, then try the direct `-kernel` boot and compare serial output.
