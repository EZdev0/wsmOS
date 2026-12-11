# Reference review and research notes

**Research snapshot:** 11 December 2026. The materials below were reviewed as design input; they are not claims that wsmOS implements the referenced systems' features. No external Rust code was copied from web search results.

**Merge round:** the three archives were re-extracted and reviewed again for the merged desktop. The per-piece decisions and the ported features are in [MERGE.md](MERGE.md); the claim-level check is in [AUDIT.md](AUDIT.md). This file keeps the wider research context.

## Supplied ZIP archives

The initial checkout contained three ZIP archives. They were extracted into a temporary review area; generated `target/` output was not copied into the product. All 36 archived Markdown files plus the repository's original `README.md` were read. The three raw ZIP bundles are intentionally omitted from the resulting source tree: they are reference inputs, not OS deliverables, and retaining the opaque archives would add redundant material without resolving the imported-source license/attribution question below.

### `aurora-os-Firebase-main.zip` — 29 Markdown files

Reviewed: `.kilocode/rules/Informationen.md`, `.kilocode/rules/Tools.md`, root `01-Project-Structure.md` through `08-Advanced-MCP-Integration.md`, `BUG_REPORT.md`, `README.md`, `analysis_and_plan.md`, the duplicate `docs/01-Project-Structure.md` through `docs/08-Advanced-MCP-Integration.md`, `docs/blueprint.md`, `extra-apps/README.md`, `home/user/README.md`, `src/docs/02-Core-Features.md`, `src/docs/03-System-Architecture.md`, `src/docs/05-Crash-And-Recovery.md`, `src/docs/07-Developer-Guide.md`, and `test_results.md`.

This archive is a Next.js/React operating-system **simulation**, not a bootable kernel. It informed the boot/workspace vocabulary, accessible app structure, visual theme, and failure/recovery ideas. Its docs are primarily German, contain duplicate/version-divergent descriptions, and describe browser state such as localStorage, simulated BIOS settings, AI flows, and `.aur` widgets. Those browser-only claims and JavaScript/TypeScript implementation are not part of this Rust OS.

### `build-a-custom-operating-system.zip` — 4 Markdown files

Reviewed: `README.md`, `docs/ARCHITECTURE.md`, `docs/TESTING.md`, and `docs/TODO.md`.

This is the selected code seed. Its `os/` subtree already contained a Rust `no_std` core, an x86_64 Multiboot kernel, a software HTML/CSS renderer, a WebAssembly C ABI, and Python QEMU automation. Those Rust crates and the Python QEMU test were extracted into this repository. The seed's Node-only web shell and `.mjs` test/render helpers were deliberately not carried over; the WASM smoke harness is Python/Wasmtime instead. Prebuilt `target/` artifacts were excluded. The desktop compositor, window manager, launcher, themes, and Rust-only desktop integration were added here.

The seed README and Cargo manifests say MIT, but the supplied archive had no standalone license file or named copyright notice. Its crate-level `license = "MIT"` declarations are preserved. The repository's pre-existing top-level `LICENSE` is GPL-3.0. Before redistribution, clarify the seed's original attribution and include the complete required MIT notice; do not silently relicense imported files.

### `operating-systemwsm.zip` — 3 Markdown files

Reviewed: `README.md`, `docs/ARCHITECTURE.md`, and `docs/SECURITY.md`.

This archive describes AxiomOS, a browser-hosted React/TypeScript environment with a small Rust reference crate, not a bootable OS. Its strongest transferable lessons were to label host capabilities explicitly, distinguish simulated tasks from native processes, validate imported state, and document the security boundary. Its web UI is not part of this repository. The repository's own preview host (`docs/preview/host.js`) is a separate, single-file ABI bridge written for this project, not copied from AxiomOS.

## Selected 2026 project and standards research

These projects were selected as representative references rather than an attempt to copy or exhaustively catalogue every OS project:

- [Redox OS](https://www.redox-os.org/) and its [April 2026 status report](https://www.phoronix.com/news/Redox-OS-April-2026): a Rust OS with a broader device, desktop, and system-service ecosystem. The relevant lesson is to test real boot/display paths and to treat hardware support as a continuing engineering project.
- [Theseus OS design principles](https://www.theseus-os.com/Theseus/book/design/idea.html): a useful contrast in how Rust type/memory safety can shape component boundaries. wsmOS does **not** claim Theseus's single-address-space isolation guarantees; its current kernel is a ring-0 prototype.
- [Servo](https://github.com/servo/servo): a substantial Rust browser-engine project. It demonstrates the scale of a production web engine; wsmOS intentionally implements a small, bounded passive-document subset and does not claim broad site compatibility.
- [WebAssembly Component Model async design](https://component-model.bytecodealliance.org/design/async.html) and [WASI 0.3](https://wasi.dev/releases/wasi-p3): relevant future directions for typed capability boundaries and async host services. The current WASM target is a raw C ABI and does not depend on WASI 0.3.
- [Rust OS comparison](https://github.com/flosse/rust-os-comparison): a survey useful for understanding the range of Rust OS architecture, maturity, and goals.

Design choices taken from these references are limited to principles: truthful scope, explicit boundaries, incremental boot tests, modular Rust code, and measurable rendering. No project is represented as an upstream dependency.

### Live landscape check (11 December 2026)

A second, current check was made before the final UI work. These links are evidence of an active Rust OS ecosystem, not new dependencies:

- [Red Bear OS 0.3.4](https://redbearos.org/) (17 November 2026) is a Redox-derived Rust microkernel that targets real x86_64 hardware and a KDE/Wayland desktop. Lesson: a desktop and device support are long-running engineering work, and claims must name the tested machines.
- [Rust OSDev, September 2026](https://rust-osdev.com/this-month/2026-09) reports an `x86_64` 0.16.0 release candidate. Lesson: keep architecture helpers and boot assumptions versioned; this project pins its own toolchain and uses a small assembly boundary instead of a hidden bootloader framework.
- [vibeOS](https://github.com/DimitriFourny/vibeOS) (created 4 December 2026) is an arm64 Rust desktop experiment with no third-party runtime code. Lesson: a small framebuffer desktop can be real and testable without a web-view stack, which matches this project's scope.
- [Redox OS](https://www.redox-os.org/) and [Theseus](https://github.com/theseus-os/Theseus) remain the two most useful architecture contrasts: a Unix-compatible microkernel ecosystem versus an intralingual single-address-space research design.

No source, assets, or branding were copied from these projects. wsmOS Aurora remains a ring-0 prototype with a software document engine, not a microkernel or a daily-driver OS.

## Scope decisions

1. Keep the actual desktop and renderer in Rust and framebuffer output; do not preserve a React/Next.js web shell.
2. Keep the shared HTML/CSS engine small and document its unsupported features rather than proxying to a full browser.
3. Treat the WASM build as a Rust artifact for an explicit host runtime, not as a complete web application.
4. Prioritize memory/interrupt/context-switch invariants, image/boot tests, and persistent storage before pursuing advanced UI or web networking.
