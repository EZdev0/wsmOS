# CI record

This file records checks that actually ran. Do not add a result without the
command output, the commit, or the Actions run that produced it.

## Local baseline, 11 December 2026

Environment: Ubuntu 24.04 container without root, Rust 1.100.1, Python 3.12,
GRUB 2.12, xorriso 1.5.6, QEMU 8.2.2. Image and emulator tools were extracted
under the ignored `os/.tools/` prefix by `make tools`.

| Command | Result |
| --- | --- |
| `python3 scripts/check_repo.py` | passed: 10 Markdown, 5 TOML, 1 YAML, 5 shell, 4 Python, 0 JavaScript/TypeScript files |
| `make fmt-check` | passed |
| `cargo test --manifest-path os/Cargo.toml -p aurora` | 78 unit + 19 integration tests passed |
| `make clippy` | passed for host, wasm32, and x86_64-unknown-none with `-D warnings` |
| `make wasm` | 27 Wasmtime smoke checks passed |
| `make image` | `GRUB path: grub-mkrescue`; El Torito record present; 3,055,616 bytes |
| `./os/scripts/test-iso-guard.sh` | data-only ISO rejected |
| `make qemu-test` | 35 QEMU checks passed (direct ELF) |
| `make qemu-iso` | 35 QEMU checks passed (GRUB ISO from `grub-mkrescue`) |
| forced fallback build and ISO boot | 35 QEMU checks passed; `GRUB path: grub-mkimage+xorriso`; 884,736 bytes |

## GitHub Actions

### Feature-branch run 48858682289 - success

- Repository: <https://github.com/EZdev0/wsmOS>
- Branch: `feat/aurora-os`
- Commit: `b5b7e299dea82e7d7df8a78366fe0903e58f3d1d`
- Event: push; run number 4, attempt 1
- Conclusion: `success`, completed 2026-12-11 19:33:26 UTC
- Run: <https://github.com/EZdev0/wsmOS/actions/runs/48858682289>
- Job `Repository, Rust, and WebAssembly verification` (150243352720):
  `success`. The repository check, `rustfmt --check`, 78 unit + 19 integration
tests, Clippy on three targets, the WebAssembly build, 27 Wasmtime checks, and
the WASM artifact upload all passed.
- Job `QEMU boot verification (direct ELF, GRUB ISO, forced fallback)`
  (150243730836): `success`. The build required `grub-mkrescue` and passed; the
direct ELF suite, GRUB ISO suite, data-only ISO rejection, forced
`grub-mkimage` + `xorriso` fallback suite, primary-image restore, and both image
artifact uploads passed.
- Artifacts: `aurora-wasm-b5b7e299...` and `aurora-images-b5b7e299...`.

This record names the code commit that introduced the CI split. A later
documentation-only commit on the same branch is checked by the same workflow;
its run is visible in the Actions tab.
