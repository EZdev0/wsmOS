# Testing and continuous integration

The checks are layered so shared algorithms, the real WebAssembly ABI, and the bare-metal boot paths have separate evidence. Run them from the repository root.

## Local commands

| Command | Coverage | Requirements |
| --- | --- | --- |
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

## What is asserted

- **Core tests** cover URL resolution, HTTP parsing, malformed/hostile HTML and CSS, style/layout behavior, framebuffer clipping and color conversion, desktop viewport/composition, keyboard decoding (shift, caps lock, releases, arrows, function keys), terminal scrollback/input bounds/marker translation/HTML escaping, VFS operations/snapshots, shell behavior, and scheduler accounting.
- **Wasmtime smoke tests** call exported version, shell, VFS, URL, HTTP, browser-layout, pixel-render, link-hit-test, and history functions. They inspect results from the compiled module rather than a mock or a hand-written WAT substitute.
- **QEMU tests** read the real serial console, issue shell commands, verify timer ticks and both worker counters advance, exercise the in-memory VFS, inject keyboard events, and compare the document viewport of framebuffer screendumps (the crop comes from the kernel's boot geometry, and the animated backdrop is excluded, so a time-only change cannot fake a workspace switch). They also focus the graphical terminal, type `calc 42` one key at a time, assert the resulting serial log line and UI counter, confirm that the terminal framebuffer changes, and type `open x` to verify the marker is translated rather than hidden. Three typed `help` runs overflow the 64-line scrollback; the test then asserts that the terminal follows the newest lines, that `Page Up` pauses follow, that `Home` reaches the oldest line, and that `End` and typing restore the followed bottom. The same flow can boot either the direct ELF or the GRUB ISO. Add `--evidence-dir docs/images` to write the overflow PNG evidence. `AURORA_FORCE_GRUB_FALLBACK=1 make image` forces the self-contained assembly path; CI builds and boots that image as well as the normal path and runs the data-only guard test.
- **Repository checks** parse every project TOML and YAML file, reject duplicate YAML keys and invalid workflow structure, require pinned action versions, syntax-check bash and Python files, check local Markdown links/newlines, require core docs, and fail if JavaScript/TypeScript source files or a root Node package appear.

## Local baseline

On 11 December 2026 the full local gate produced 78 unit and 19 integration
tests, 27 Wasmtime ABI checks, and 35 QEMU checks for each of the direct ELF,
primary ISO, and forced fallback ISO paths. The primary ISO was built with
`GRUB path: grub-mkrescue`; the fallback reported `grub-mkimage+xorriso`. Exact
commands and sizes are in [the CI record](CI.md).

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
