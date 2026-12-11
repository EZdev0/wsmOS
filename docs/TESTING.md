# Testing and continuous integration

The checks are layered so shared algorithms, the real WebAssembly ABI, and the bare-metal boot paths have separate evidence. Run them from the repository root.

## Local commands

| Command | Coverage | Requirements |
| --- | --- | --- |
| `make verify` | The complete local gate with the same layers as CI: repository check, `rustfmt`, Clippy, unit/integration tests, WASM smoke, primary image, both boot paths, the ISO guard, and the forced fallback | All requirements below |
| `python scripts/check_repo.py` | Required docs, Markdown links, TOML, duplicate-free YAML, workflow structure and action pins, bash/Python syntax, and JavaScript/TypeScript source ban | Python 3.11+, PyYAML, bash |
| `make fmt-check` | Whole-workspace `rustfmt --check` | Rust stable with rustfmt |
| `cargo test --manifest-path os/Cargo.toml -p aurora` | `no_std` core unit tests, terminal model, and HTML/CSS/layout/raster integration tests | Rust stable |
| `make clippy` | Shared core, WASM target, and kernel target with `-D warnings` | Rust targets installed |
| `make wasm` | Compiles the Rust module and runs the C ABI smoke suite against the actual `.wasm` | Rust WASM target, Python Wasmtime |
| `make kernel` | Builds the freestanding kernel ELF image | Rust kernel target, `objcopy` |
| `make tools` | Extracts GRUB, xorriso, and QEMU under the ignored `os/.tools/` prefix when the host has no root access; exits immediately when the host tools exist | Python 3.11+, network, `dpkg-deb` |
| `make image` | Builds the GRUB BIOS ISO with `grub-mkrescue -d`, falls back to `grub-mkimage` + `xorriso` when needed, checks the Multiboot image when `grub-file` is present, and rejects an ISO without a full-line El Torito boot record | Kernel tools, GRUB tools, and `xorriso` |
| `./os/scripts/build-iso.sh --check-iso PATH` | Validates an existing ISO and exits non-zero for a missing or data-only image | `xorriso` |
| `./os/scripts/test-iso-guard.sh` | Creates a data-only ISO and asserts that `--check-iso` rejects it | `xorriso` |
| `make qemu-test` | Direct Multiboot boot, COM1 shell, scheduler progress, VFS operations, keyboard IRQ, and framebuffer output | Kernel image, QEMU |
| `make qemu-iso` | The same smoke checks, booting the generated GRUB ISO | ISO, QEMU |

## One-command gate

```sh
make verify
```

This is the single local command for the full check. It requires the real
`grub-mkrescue` path for the primary image, boots the direct ELF and the ISO,
rejects a data-only ISO, boots the forced `grub-mkimage` + `xorriso` fallback,
and rebuilds the primary image at the end.

Real output from 11 December 2026 (exit status 0):

```text
Repository checks passed: 10 Markdown files, 5 TOML files, 1 YAML workflow/config files, 6 shell scripts, 4 Python files, 0 JavaScript/TypeScript files.
test result: ok. 78 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
27 Wasmtime smoke checks passed
Built .../aurora-kernel.elf (353140 bytes)
ISO check: El Torito boot record present
Built .../aurora.iso (3055616 bytes); GRUB path: grub-mkrescue
35 QEMU boot tests passed (ELF)
35 QEMU boot tests passed (ISO)
ISO guard rejected the data-only image
Built .../aurora.iso (884736 bytes); GRUB path: grub-mkimage+xorriso
35 QEMU boot tests passed (ISO)
Built .../aurora.iso (3055616 bytes); GRUB path: grub-mkrescue
verify: all local gates passed
```

The command does not cover physical hardware, mouse input, a network stack,
persistent storage, UEFI, SMP, or a browser host for the WebAssembly module.
It runs in QEMU only and does not measure performance or code coverage.

## What is asserted

- **Core tests** cover URL resolution, HTTP parsing, malformed/hostile HTML and CSS, style/layout behavior, framebuffer clipping and color conversion, desktop viewport/composition, keyboard decoding (shift, caps lock, releases, arrows, function keys), terminal scrollback/input bounds/marker translation/HTML escaping, VFS operations/snapshots, shell behavior, and scheduler accounting.
- **Wasmtime smoke tests** call exported version, shell, VFS, URL, HTTP, browser-layout, pixel-render, link-hit-test, and history functions. They inspect results from the compiled module rather than a mock or a hand-written WAT substitute.
- **QEMU tests** read the real serial console, issue shell commands, verify timer ticks and both worker counters advance, exercise the in-memory VFS, inject keyboard events, and compare the document viewport of framebuffer screendumps (the crop comes from the kernel's boot geometry, and the animated backdrop is excluded, so a time-only change cannot fake a workspace switch). They also focus the graphical terminal, type `calc 42` one key at a time, assert the resulting serial log line and UI counter, confirm that the terminal framebuffer changes, and type `open x` to verify the marker is translated rather than hidden. Three typed `help` runs overflow the 64-line scrollback; the test then asserts that the terminal follows the newest lines, that `Page Up` pauses follow, that `Home` reaches the oldest line, and that `End` and typing restore the followed bottom. The same flow can boot either the direct ELF or the GRUB ISO. Add `--evidence-dir docs/images` to write the overflow PNG evidence. `AURORA_FORCE_GRUB_FALLBACK=1 make image` forces the self-contained assembly path; CI builds and boots that image as well as the normal path and runs the data-only guard test.
- **Repository checks** parse every project TOML and YAML file, reject duplicate YAML keys and invalid workflow structure, require pinned action versions, syntax-check bash and Python files, check local Markdown links/newlines, require core docs, and fail if JavaScript/TypeScript source files or a root Node package appear.

## Local baseline

On 11 December 2026 `make verify` produced 78 unit and 19 integration tests,
27 Wasmtime ABI checks, and 35 QEMU checks for each of the direct ELF, primary
ISO, and forced fallback ISO paths. The primary ISO was built with
`GRUB path: grub-mkrescue` at 3,055,616 bytes; the fallback reported
`grub-mkimage+xorriso` at 884,736 bytes. The same run rejected a data-only ISO
and restored the primary image. Exact commands and sizes are in
[the CI record](CI.md).

## QEMU screen-session evidence

This command boots the real GRUB ISO and writes eight frames from one run. It
also runs the full 35-check ISO suite. This is the exact command that produced
every file in the table.

```sh
python3 os/scripts/qemu-test.py --iso --session-dir docs/images/boot-session
```

| File | What the frame shows |
| --- | --- |
| `images/boot-session/boot-01.png` | SeaBIOS 1.16.3 reports `Booting from DVD/CD...` |
| `images/boot-session/boot-02.png` | First Rust desktop frame; Overview with the live `IP` counter |
| `images/boot-session/boot-03.png` | Later boot frame; the live `IP` counter advanced |
| `images/boot-session/terminal-command.png` | Graphical terminal after typing `calc 42`; output `42` |
| `images/boot-session/terminal-overflow.png` | Terminal after three `help` runs; output overflows the viewport |
| `images/boot-session/workspace-files.png` | Files workspace with the in-memory VFS root |
| `images/boot-session/workspace-monitor.png` | Monitor workspace with live kernel-thread counters |
| `images/boot-session/workspace-render-lab.png` | Render Lab with the Rust HTML/CSS layout |

The frames prove the screen output of this QEMU run. They do not prove input
latency, physical hardware output, or the behavior of a different QEMU or VGA
implementation; the serial assertions in the same run cover the state changes.

## CI workflow

`.github/workflows/ci.yml` has two jobs. **Repository, Rust, and WebAssembly
verification** runs the repository checks (which include Python and bash
syntax), `rustfmt --check`, Rust core tests, target-aware Clippy with
`-D warnings`, and the WebAssembly build plus Wasmtime smoke tests. **QEMU boot
verification (direct ELF, GRUB ISO, forced fallback)** installs GRUB and QEMU,
builds the images, boots both primary paths, rejects a generated data-only ISO,
and builds plus boots the forced `grub-mkimage` + `xorriso` fallback. The `.iso`
and `.elf` artifacts are uploaded only after both jobs succeed.

Clippy runs for the host, WebAssembly, and freestanding kernel targets with `-D warnings`; the baseline is clean under the stable toolchain. CI enforces a full-tree `rustfmt --check`; see `AGENTS.md` before changing that policy.

## Terminal overflow evidence

These images come from the same typed-command sequence in the QEMU suite. The terminal is overflowed with three `help` runs, so the document is much taller than its 513-pixel viewport.

![Terminal follows the newest output at the bottom of the overflow](images/terminal-follow.png)

*Auto-follow: the newest command output and prompt stay visible.*

![Terminal paused with older output after Page Up](images/terminal-paused.png)

*`Page Up` pauses follow and moves into older scrollback; the newest prompt is no longer visible.*

![Terminal at the newest output after End](images/terminal-resumed.png)

*`End` (and typing) resumes follow and returns to the bottom; the serial-checked `kinfo` values cover the same state transitions.*

Regenerate them with:

```sh
python os/scripts/qemu-test.py --evidence-dir docs/images
```

## Reporting results honestly

A source checkout alone does not prove a kernel boots. Record the exact command, target, QEMU version, and serial log when reporting a hardware/QEMU result. If Rust, Wasmtime, GRUB, or QEMU is unavailable, say which layer was not run; do not substitute a generated success message for a test.
