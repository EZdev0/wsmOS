# wsmOS Aurora

**Repository:** <https://github.com/EZdev0/wsmOS>

**An experimental x86_64 operating system and software renderer written in Rust.** The bare-metal kernel boots through Multiboot, enters long mode, programs its own interrupt and timer paths, schedules ring-0 kernel threads, and paints a floating desktop, a live terminal, and HTML/CSS documents into a linear framebuffer.

> **Scope, honestly:** this is an early hobby/learning OS, not a secure general-purpose system. It currently has one privilege level, a bootstrap identity map, an in-memory VFS, legacy PIC/PIT input, a QEMU/Bochs framebuffer path, and no persistent disk, mouse, network driver, or process isolation. See [the roadmap](docs/ROADMAP.md).

![Aurora desktop after a real GRUB ISO boot in QEMU](docs/images/boot-session/boot-02.png)

## Rust-first runtime

The kernel, desktop compositor, window manager, launcher, themes, browser/document engine, shell, VFS, scheduler model, WebAssembly ABI, and renderer are Rust. The small x86_64 bootstrap is inline assembly inside the Rust kernel crate. Repository tooling and QEMU automation are Python and shell. The only browser JavaScript in the repository is `docs/preview/host.js`, a single glue file that calls the WebAssembly C ABI for the published preview; it holds no OS logic and makes no third-party request.

## What is implemented

- Multiboot 1 kernel entry and an x86_64 long-mode transition.
- IDT, legacy PIC remapping, PIT timer, serial console, PS/2 keyboard IRQ, and QEMU/Bochs VBE linear framebuffer.
- Timer-driven ring-0 kernel-thread switching in QEMU.
- A small `no_std + alloc` Rust core: URL and HTTP parsing, HTML tree building, CSS parsing/cascade, block/inline/list/table layout, bitmap text, software rasterization, an in-memory VFS, and shell commands.
- A Rust desktop compositor with a boot screen, anti-aliased shell text, a green constellation wallpaper, a glass top bar and dock, desktop icons, and ten applications: Overview, Browser, Terminal, Files, Monitor, Render Lab, Editor, Settings, Calculator, Documents.
- Animated shell motion in the shared core: the boot screen lifts into the desktop, windows scale and slide open, and the dock lifts on hover. The host asks the core whether another animation frame is needed.
- A floating window manager: open, focus, z-order, minimize, close, maximize/restore, keyboard move, keyboard resize, and Alt+Tab cycling, with bounds clamping.
- A searchable app launcher (`Ctrl+K`) with ranked matches, a theme system (four accents, three wallpapers, motion toggle), and keyboard shortcuts.
- A live terminal with history recall, line kill, Tab completion, and bounded scrollback, running the same shell as the serial console.
- A Rust WebAssembly C-ABI build, executed by the Python smoke harness through Wasmtime.
- A self-contained WebAssembly desktop preview (`docs/preview/`) that runs the same compositor, window manager, theme, shell, and VFS; the host only copies pixels and forwards input.
- Unit/integration tests, Python repository/YAML checks, a bootable GRUB ISO build, and direct ELF/ISO QEMU boot tests in CI.

## Quick start

Requirements: stable Rust, `rustup`, Python 3.11+, and a host with the tools listed in [Booting](docs/BOOTING.md). CI installs the freestanding targets, Wasmtime, GRUB, and QEMU explicitly.

```sh
rustup target add x86_64-unknown-none wasm32-unknown-unknown
python -m pip install -r tools/requirements.txt

make tools       # fetches GRUB/xorriso/QEMU into os/.tools when there is no root
make check       # docs, links, TOML, workflow YAML, shell/Python syntax, language scope
make fmt-check   # rustfmt over the whole workspace
make test        # no_std core unit and integration tests
make clippy      # Clippy for host, WASM, and kernel targets (warnings are errors)
make wasm        # build os/dist/aurora.wasm and run its ABI under Wasmtime
make preview     # copy the module to docs/preview and smoke-test the committed copy
make preview-browser # drive the preview host in Chromium; needs Playwright (see Testing)
make kernel      # build os/dist/aurora-kernel.elf
make image       # build os/dist/aurora.iso (GRUB tools and xorriso; validated boot record)
make qemu-test   # direct Multiboot ELF boot tests
make qemu-iso    # GRUB ISO boot tests
make verify      # full gate: checks, fmt, clippy, tests, WASM, image, both boots, fallback
```

`make image` first tries the host `grub-mkrescue`. It accepts that result only when `xorriso` reports a real El Torito boot record, and otherwise assembles the ISO with `grub-mkimage` plus `xorriso`. The last line names the path used. When there is no root access, `make tools` extracts GRUB, xorriso, and QEMU under the ignored `os/.tools/` prefix; the builder then uses `grub-mkrescue -d os/.tools/root/usr/lib/grub/i386-pc`. For a relocated GRUB install, set `GRUB_ROOT` to the prefix that contains `bin/grub-mkimage` and `lib/grub/i386-pc`; the builder also detects `/tmp/grub-root/usr` in the workshop image. A build that cannot produce a real El Torito image exits non-zero; `make qemu-iso` is the separate proof that the image boots.

To boot interactively after building the ISO:

```sh
qemu-system-x86_64 -cdrom os/dist/aurora.iso -m 128 -serial stdio
```

## Preview in a browser

The shared Rust core also runs as WebAssembly. Open `docs/preview/index.html` through any static HTTP server (for example `python3 -m http.server -d docs`). GitHub Pages publishes it from `main` + `/docs` at `https://ezdev0.github.io/wsmOS/preview/`; the site entry is `https://ezdev0.github.io/wsmOS/`.

The preview is one HTML file, one local script, and one local `.wasm` file. It loads only those three files from its own origin and makes no third-party request. The Rust core opens on a painted boot screen; press `Enter` or click once the status says ready. The desktop then shows a glass top bar, seven desktop icons, a glass dock, the launcher, and floating windows for Terminal, Files, Editor, Settings, Monitor, Calculator, and Documents. The Rust core paints every pixel and handles every click, key, and animation frame; `host.js` only copies the RGBA framebuffer into one canvas, forwards input, and stores the VFS and theme in `localStorage`. The same compositor, window manager, theme, shell, and VFS run in the kernel; the kernel adds its hardware paths.

![Rust boot screen](docs/images/preview-boot.png)

![Rust desktop with the Terminal window](docs/images/preview-desktop.png)

See [keyboard controls and boot diagnostics](docs/BOOTING.md) and the [test matrix](docs/TESTING.md).

## Windows and controls

`F1`-`F6` open or focus an app window in the kernel. The desktop is a floating window stack over one framebuffer; the focused window renders live page pixels, background windows show a labelled app card. In the browser preview, press `Enter` on the boot screen, then click a desktop icon or a dock slot, or open the launcher. The pointer drags, resizes, minimizes, maximizes, and closes windows. The three traffic lights are on the left of each title bar; a dock click on the focused app minimizes it, and a running dot marks open apps.

| Kernel key | Action |
| --- | --- |
| `F1` ... `F6` | Open or focus Overview, Browser, Terminal, Files, Monitor, Render Lab |
| `Alt+Tab` | Cycle the focused window |
| `Ctrl+K` | Open the app launcher; type to filter, `Enter` opens the first match, `Esc` closes |
| `Ctrl+T` | Cycle the theme accent |
| `Ctrl+M` | Minimize the focused window |
| `Ctrl+W` | Close the focused window |
| `Ctrl+Space` | Maximize or restore the focused window |
| `Alt+Arrow` | Move the focused window; `Alt+Shift+Arrow` resizes it |
| `Esc` | Close the launcher or leave the terminal |
| Arrow / Page Up / Page Down | Scroll the focused page; the terminal pauses auto-follow |
| Home / End | Jump to top / bottom; `End` resumes terminal follow |

In the browser desktop, the pointer does the window work and the keyboard follows the same shortcuts, except that `Ctrl+T` opens the terminal window (the kernel uses it for the theme accent).

The graphical terminal and the COM1 serial shell run the same shell commands (`help`, `ls /`, `cat /etc/os-release`, `ps`, `free`, `kinfo`, `tree /etc`, `theme cyan`, `poweroff`) against the same in-memory system. The files and processes shown by the shared core must not be confused with isolated user processes or on-disk storage.

## Repository map

```text
AGENTS.md                    Contribution and agent rules
.github/workflows/ci.yml     Verification and QEMU boot jobs
scripts/check_repo.py        Repo/docs/TOML/workflow/syntax/language-scope checker
docs/                        Architecture, merge record, audit, boot, testing, status, CI, roadmap
docs/preview/                Self-contained WebAssembly preview (HTML + host.js + aurora.wasm)
docs/index.html              Static project landing page for GitHub Pages
os/crates/aurora/            no_std core, browser engine, WM, launcher, themes, VFS, shell
os/crates/aurora-kernel/     x86_64 kernel, boot path, hardware, framebuffer UI
os/crates/aurora-wasm/       Rust-only WebAssembly C ABI
os/scripts/                  Kernel, WASM, ISO builders and QEMU harness
os/scripts/fetch-tools.*     Rootless GRUB/xorriso/QEMU prefix for the workshop image
os/tests/wasm_smoke.py       Execute the real WASM ABI with Wasmtime
```

Generated files under `os/target/` and `os/dist/` are intentionally ignored by Git. The only committed WebAssembly file is `docs/preview/aurora.wasm`, the preview's module. Read [the merge record](docs/MERGE.md) for the supplied archives, [the audit](docs/AUDIT.md) for claim-level evidence, and [the reference review](docs/REFERENCE_REVIEW.md) for how the archives and 2026 OS/runtime research informed this Rust-first direction.

## License

The repository's top-level license is GPL-3.0. The selected Rust seed's README and Cargo manifests declared MIT; the corresponding crate metadata is preserved. See [the reference review](docs/REFERENCE_REVIEW.md) for the supplied-archive provenance and the license caveat.
