# CI record

This file records checks that actually ran. Do not add a result without the
command output, the commit, or the Actions run that produced it.

## Local baseline, 11 December 2026

Environment: Ubuntu 24.04 container without root, Rust 1.100.1, Python 3.12,
GRUB 2.12, xorriso 1.5.6, QEMU 8.2.2. Image and emulator tools were extracted
under the ignored `os/.tools/` prefix by `make tools`.

| Command | Result |
| --- | --- |
| `python3 scripts/check_repo.py` | passed: 12 Markdown, 5 TOML, 1 YAML, 6 shell, 5 Python, 1 JavaScript/TypeScript file (the preview host) |
| `make fmt-check` | passed |
| `cargo test --manifest-path os/Cargo.toml -p aurora` | 120 unit + 19 integration tests passed |
| `make clippy` | passed for host, wasm32, and x86_64-unknown-none with `-D warnings` |
| `make wasm` | 38 Wasmtime smoke checks passed |
| `make preview` | module copied to `docs/preview/aurora.wasm`; 38 ABI checks passed against the committed copy |
| `make image` | `GRUB path: grub-mkrescue`; El Torito record present; 3,106,816 bytes |
| `./os/scripts/test-iso-guard.sh` | data-only ISO rejected |
| `make qemu-test` | 48 QEMU checks passed (direct ELF) |
| `make qemu-iso` | 48 QEMU checks passed (GRUB ISO from `grub-mkrescue`) |
| forced fallback build and ISO boot | 48 QEMU checks passed; `GRUB path: grub-mkimage+xorriso`; 935,936 bytes |
| `make verify` | exit 0; `verify: all local gates passed` |

`make preview-browser` needs Chromium system libraries that this rootless
container does not have. The CI verification job installs Playwright and
Chromium and runs the host test on every push; its result is recorded below.

## Local shell revision, 12 December 2026

Environment: the same rootless Ubuntu 24.04 container, Rust 1.100.1, Python
3.12, and the extracted `os/.tools/` prefix. The desktop now has a Rust boot
screen, an anti-aliased shell font, a glass dock, and frame-driven motion.

| Command | Result |
| --- | --- |
| `python3 scripts/check_repo.py` | passed: 12 Markdown, 5 TOML, 1 YAML, 6 shell, 6 Python, 1 JavaScript/TypeScript file |
| `make fmt-check` | passed |
| `cargo test --manifest-path os/Cargo.toml -p aurora` | 128 unit + 19 integration tests passed |
| `cargo clippy` on host, `wasm32-unknown-unknown`, and `x86_64-unknown-none` | passed with `-D warnings` |
| `make wasm` | 41 Wasmtime smoke checks passed |
| `make preview` | 41 ABI checks passed against the committed 508,677-byte module |
| `make image` | `GRUB path: grub-mkrescue`; El Torito record present; 3,112,960 bytes; kernel ELF 409,888 bytes |
| `make qemu-iso` / forced fallback | 48 QEMU checks each; fallback image 942,080 bytes |
| `make verify` | exit 0; `verify: all local gates passed` |
| `cargo run -p aurora --example snapshot` | wrote boot, desktop, launcher, drag, and phone frames |

`make preview-browser` was not run in this container because Chromium system
libraries are absent. GitHub Actions ran it for commit `4e8bb1f`; all 21 checks
passed in job 150631891971, step `Test the browser host input path`.

## GitHub Actions

### Main-branch run 48974255687 - success (Rust boot screen and glass shell)

- Repository: <https://github.com/EZdev0/wsmOS>
- Branch: `main`
- Commit: `4e8bb1f`
- Event: push; run number 20, attempt 1
- Conclusion: `success`, completed 2026-12-12 12:34:52 UTC
- Run: <https://github.com/EZdev0/wsmOS/actions/runs/48974255687>
- Pages build and deployment (48974254108): `success`; the published
  `preview/` serves `host.js?v=6` and the 508,677-byte module.
- Job `Repository, Rust, and WebAssembly verification` (150631891971):
  `success`, completed 12:30:02 UTC. Repository checks, `rustfmt --check`,
  128 unit + 19 integration tests, Clippy on three targets, the WebAssembly
  build, 41 Wasmtime checks, the committed-preview ABI check, and the
  21-check Chromium host test passed. The boot tap, Terminal, launcher,
  and phone path ran in that job.
- Job `QEMU boot verification (direct ELF, GRUB ISO, forced fallback)`
  (150632269841): `success`, completed 12:34:52 UTC. The required
  `grub-mkrescue` image, 48 checks on the direct ELF, 48 on the ISO, the
  data-only ISO rejection, 48 on the forced fallback, the primary-image
  restore, and the image upload passed.

### Main-branch run 48897467319 - success (browser desktop, final)

- Repository: <https://github.com/EZdev0/wsmOS>
- Branch: `main`
- Commit: `4e5676552e02eab1f0a1d9a238972ad1d8984523`
- Event: push; run number 18, attempt 1
- Conclusion: `success`, completed 2026-12-11 23:30:06 UTC
- Run: <https://github.com/EZdev0/wsmOS/actions/runs/48897467319>
- Job `Repository, Rust, and WebAssembly verification` (150379602676):
  `success`. Repository checks, `rustfmt --check`, 120 unit + 19 integration
  tests, Clippy on three targets, the WebAssembly build, 38 Wasmtime checks,
  the committed-preview ABI check, and the 17-check Chromium host test passed.
  The host test ran on 2026-12-11 at 23:25 UTC.
- Job `QEMU boot verification (direct ELF, GRUB ISO, forced fallback)`
  (150380365291): `success`. The required `grub-mkrescue` image, 48 checks on
  the direct ELF, 48 on the ISO, the data-only ISO rejection, 48 on the forced
  fallback, the primary-image restore, and the image upload passed.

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

### Main-branch run 48861055685 - success

- Repository: <https://github.com/EZdev0/wsmOS>
- Branch: `main`
- Commit: `71c3624fb0c2350ee16423ec3a0f0a5f634c0d65`, fast-forward from
  `b81b6cccb082a033dec9d652beaf6812c80a7db3`
- Event: push; run number 6, attempt 1
- Conclusion: `success`, completed 2026-12-11 19:47:08 UTC
- Run: <https://github.com/EZdev0/wsmOS/actions/runs/48861055685>
- Job `Repository, Rust, and WebAssembly verification` (150251753167):
  `success`, completed 19:43:31 UTC. All repository, Rust, Clippy, and WASM
  steps passed.
- Job `QEMU boot verification (direct ELF, GRUB ISO, forced fallback)`
  (150252365074): `success`, completed 19:47:07 UTC. The required
  `grub-mkrescue` build, all three boot paths, the data-only ISO rejection,
  and the image upload passed.
- Artifacts: `aurora-wasm-71c3624...` (109,553 bytes) and
  `aurora-images-71c3624...` (2,507,898 bytes).

### Main-branch run 48884740615 - success (audit fixes, 106 tests)

- Repository: <https://github.com/EZdev0/wsmOS>
- Branch: `main`
- Commit: `134fba3b1596a500668fa4b3c4b4a4e52ea3a5d1`
- Event: push; run number 12, attempt 1
- Conclusion: `success`, completed 2026-12-11 22:05:24 UTC
- Run: <https://github.com/EZdev0/wsmOS/actions/runs/48884740615>
- Both jobs passed. The verification job ran 106 unit + 19 integration tests,
  Clippy on three targets, 27 Wasmtime checks, and the committed-preview ABI
  check. The boot job passed the required `grub-mkrescue` build, 48 checks on
  the direct ELF, 48 on the ISO, the data-only ISO rejection, 48 on the forced
  fallback, and restored the primary image.
- This commit adds the app-identity guard test, removes three unused window
  helpers, and fixes the preview wording found in review.

### Main-branch run 48881649017 - success (merged desktop)

- Repository: <https://github.com/EZdev0/wsmOS>
- Branch: `main`
- Commit: `fe8c1e3408d5aba72212011f3ebe95325a0dddff`
- Event: push; run number 10, attempt 1
- Conclusion: `success`, completed 2026-12-11 21:46:09 UTC
- Run: <https://github.com/EZdev0/wsmOS/actions/runs/48881649017>
- Job `Repository, Rust, and WebAssembly verification` (150324551382):
  `success`. Repository checks (12 Markdown, 5 TOML, 1 YAML, 6 shell, 4 Python,
  1 JavaScript file), 105 unit + 19 integration tests, Clippy on three targets,
  the WebAssembly build, 27 Wasmtime checks, the committed-preview ABI check,
  and the WASM artifact upload all passed.
- Job `QEMU boot verification (direct ELF, GRUB ISO, forced fallback)`
  (150324884360): `success`. The required `grub-mkrescue` image, the direct
  ELF suite, the GRUB ISO suite, the data-only ISO rejection, the forced
  `grub-mkimage` + `xorriso` fallback suite, the primary-image restore, and the
  image upload all passed. Each suite reports 48 checks.
- Round commits: `721f338` (window manager, launcher, themes, shell), `4da0fbc`
  (merge record, audit, preview, docs), `83f2792` (distinct desktop frame and
  refreshed images), `fe8c1e3` (local baseline and Pages limit).

A later documentation-only commit on `main` is checked by the same workflow;
its run is visible in the Actions tab.

### Main-branch run 48862214000 - success

- Repository: <https://github.com/EZdev0/wsmOS>
- Branch: `main`
- Commit: `a4d8a804c6509d17b97eb42701e4da715481a4d8`
- Event: push; run number 7, attempt 1
- Conclusion: `success`, completed 2026-12-11 19:53:18 UTC
- Run: <https://github.com/EZdev0/wsmOS/actions/runs/48862214000>
- Job `Repository, Rust, and WebAssembly verification` (150255899933):
  `success`, completed 19:49:40 UTC.
- Job `QEMU boot verification (direct ELF, GRUB ISO, forced fallback)`
  (150256179561): `success`, completed 19:53:17 UTC.

### Feature-branch run 49660210053 - success

- Repository: <https://github.com/EZdev0/wsmOS>
- Branch: `freebuff/429a16cf0cdfe494ce37a5f5`; pull request
  <https://github.com/EZdev0/wsmOS/pull/2>, merged into `main` as `9c95349`
- Commit: `0edef31b31f79236d86537eaaf6b95e9161de624`
- Event: push; run number 30, attempt 1
- Conclusion: `success`, completed 2026-12-15 22:24:23 UTC
- Run: <https://github.com/EZdev0/wsmOS/actions/runs/49660210053>
- Job `Repository, Rust, and WebAssembly verification` (152956437951):
  `success`, completed 22:19:49 UTC. Repository checks, 163 + 20 host tests
  without scripts and 171 + 20 with the script feature, Clippy on host, WASM,
  and kernel, the fetch proxy tests, the 9,126,437-byte WASM build, 61
  Wasmtime checks, the committed-preview ABI check, 148 app/hostile, 15 proxy,
  and 36 engine Chromium checks, and the WASM artifact upload all passed.
- Job `QEMU boot verification (direct ELF, GRUB ISO, forced fallback)`
  (152962254116): `success`, completed 22:24:23 UTC. The direct ELF, GRUB ISO,
  data-only guard, forced fallback, and primary-image restore all passed with
  48 boot checks each.

### Feature-branch run 49914544180 - success (online transport and error pages)

- Repository: <https://github.com/EZdev0/wsmOS>
- Branch: `freebuff/online-transport`; pull request
  <https://github.com/EZdev0/wsmOS/pull/3>, merged into `main` as `abbddb6`
- Commit: `a5f3279f47de4d33e90e3094fd2234f97ff1ed94`
- Event: push; run number 34, attempt 1
- Conclusion: `success`, completed 2026-12-16 22:07:28 UTC
- Run: <https://github.com/EZdev0/wsmOS/actions/runs/49914544180>
- Job `Repository, Rust, and WebAssembly verification` (153836573986):
  `success`, completed 22:02:49 UTC. Repository checks, 167 + 20 host tests
  without scripts and 175 + 20 with the script feature, Clippy on host, WASM,
  and kernel, the fetch proxy tests, the 9,158,849-byte WASM build, 61
  Wasmtime checks, the committed-preview ABI check, 154 app/hostile, 58
  transport-chain (42 stub + 16 live), 15 proxy, and 36 engine Chromium checks,
  and the WASM artifact upload all passed.
- Job `QEMU boot verification (direct ELF, GRUB ISO, forced fallback)`
  (153841810655): `success`, completed 22:07:27 UTC. The direct ELF, GRUB ISO,
  data-only guard, forced fallback, and primary-image restore all passed.
