# Booting and local development

wsmOS Aurora is an experimental kernel intended to be booted in QEMU first. Do not write the generated image to a physical disk: it is a BIOS-oriented development image without a production installer or hardware-safety guarantees.

## Requirements

- Stable Rust with the `x86_64-unknown-none` and `wasm32-unknown-unknown` targets.
- Python 3.11+ and the packages in `tools/requirements.txt` for the repository checker and Wasmtime smoke test.
- `objcopy` (from GNU binutils) for the Multiboot ELF container.
- `qemu-system-x86_64` for boot tests and interactive use.
- `grub-mkrescue` or `grub-mkimage` with the GRUB `i386-pc` modules, plus `xorriso`, for the BIOS ISO image. `grub-file` is optional.
- Root access for the package manager, or `make tools` to extract GRUB, xorriso, and QEMU under `os/.tools/`.

On Debian/Ubuntu, the image/emulator tools can be installed with:

```sh
sudo apt-get install binutils grub-common grub-pc-bin qemu-system-x86 xorriso
```

Set up the Rust targets and Python tooling:

```sh
rustup target add x86_64-unknown-none wasm32-unknown-unknown
python -m pip install -r tools/requirements.txt
```

## Rootless tool prefix

When the host has no root access and no GRUB, xorriso, or QEMU, fetch the Ubuntu
noble packages into the repository instead:

```sh
make tools
```

The fetcher verifies every package SHA-256 and extracts it under `os/.tools/`,
which is ignored by Git. `build-iso.sh`, `test-iso-guard.sh`, and `qemu-test.py`
detect the prefix automatically. `QEMU_MODULE_DIR` and a merged data directory
let the relocated QEMU binary load its acceleration modules and SeaBIOS. CI does
not use this path; it installs the same tools with `apt` on the runner.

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

The builder tries the host `grub-mkrescue` first and passes `-d "$GRUB_MODULE_DIR"`, so a relocated module tree works. A successful command is not enough: the result must have a real El Torito boot record. If the record is missing, the builder assembles the ISO with `grub-mkimage`, an explicit module list, and `xorriso` instead. The final line reports `GRUB path: grub-mkrescue` or `GRUB path: grub-mkimage+xorriso`. A data-only image makes the build exit non-zero; it is never left as `dist/aurora.iso`.

For GRUB unpacked under a prefix instead of installed, set the prefix:

```sh
GRUB_ROOT=/path/to/usr make image
```

The prefix must contain `bin/grub-mkimage` and `lib/grub/i386-pc`. The builder also detects `/tmp/grub-root/usr`, the relocated prefix used in the workshop image. To validate an existing image without rebuilding:

```sh
./os/scripts/build-iso.sh --check-iso os/dist/aurora.iso
```

## Interactive controls

- `F1` through `F6`: open or focus Overview, Browser, Terminal, Files, Monitor, and Render Lab at any time.
- `Alt+Tab`: cycle the focused window. `Ctrl+M` minimizes, `Ctrl+W` closes, `Ctrl+Space` maximizes/restores.
- `Ctrl+K`: open the app launcher; type to filter, `Enter` opens the first match, `Esc` closes it.
- `Ctrl+T`: cycle the theme accent. `Alt+arrows` move the focused window; `Alt+Shift+arrows` resize it.
- Terminal: type a command, `Backspace` edits, `Enter` runs it, `Esc` closes the launcher or leaves the terminal.
- Arrow keys: scroll by a small increment. In the terminal this pauses auto-follow.
- Page Up / Page Down: scroll by a larger increment. `Home` jumps to the top and `End` resumes follow.
- QEMU serial input: the COM1 shell remains available (`help`, `ls`, `cat`, `ps`, `free`, `kinfo`, `poweroff`).

The on-screen terminal is a live input path: IRQ1 fills a bounded scan-code ring, the Rust decoder turns set-1 codes into key presses, and `Enter` calls the same `Os::exec` used by COM1. It is not a screenshot of a terminal and does not need a host terminal.

## Build WebAssembly

```sh
make wasm
```

This builds `os/dist/aurora.wasm` from the Rust C-ABI crate and executes it with Wasmtime via `os/tests/wasm_smoke.py`. The repository's only browser loader is `docs/preview/host.js`, the single-file glue for the published preview. It copies the Rust desktop framebuffer into one canvas and forwards pointer and key events; it paints no UI of its own. `make preview` copies the module there and re-runs the ABI suite against the copy. Any other host must explicitly provide the memory, lifecycle, and UI/network capabilities it wants to expose.

## Troubleshooting

- `target may not be installed`: run `rustup target add x86_64-unknown-none wasm32-unknown-unknown`.
- `objcopy is required`: install GNU binutils and ensure the correct `objcopy` is on `PATH`.
- `grub-mkrescue` or `xorriso` missing: run `make tools` or install the GRUB PC utilities and xorriso. If GRUB is unpacked under a prefix, set `GRUB_ROOT` as shown above.
- No framebuffer message or a blank display: use QEMU's standard VGA device; the current display driver specifically probes the Bochs/QEMU VBE PCI device.
- QEMU exits on a guest fault: preserve the serial log. The kernel reports the exception vector, error value, instruction pointer, and page-fault address where applicable.
- The ISO does not boot: first run `grub-file --is-x86-multiboot os/dist/aurora-kernel.elf`, then try the direct `-kernel` boot and compare serial output. Run `./os/scripts/build-iso.sh --check-iso os/dist/aurora.iso`; it rejects an ISO that has no El Torito boot record. If `make image` reports the `grub-mkimage+xorriso` fallback, the host `grub-mkrescue` modules were misplaced, but the resulting image is still the supported BIOS image.
