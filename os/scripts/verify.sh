#!/usr/bin/env bash
# Run every local gate with the same layers as CI and report the boot evidence.
#
# The primary image must use the real grub-mkrescue path. The script then
# proves the direct ELF, the primary ISO, the data-only guard, and the forced
# grub-mkimage + xorriso fallback before it restores the primary image.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/../.."

# Rebuild the primary image if any later stage fails, so a failed fallback run
# does not leave the 884,736-byte fallback image in os/dist.
PRIMARY_RESTORED=0
restore_primary() {
  local rc=$?
  if [ "$PRIMARY_RESTORED" -ne 1 ]; then
    echo "verify: restoring the primary image after exit $rc" >&2
    env -u AURORA_FORCE_GRUB_FALLBACK AURORA_REQUIRE_GRUB_MKRESCUE=1 ./os/scripts/build-iso.sh >&2 \
      || echo "verify: warning: primary image restore failed" >&2
  fi
  exit "$rc"
}
trap restore_primary EXIT

echo "== repository, docs, YAML, shell, Python =="
make check

echo "== rustfmt =="
make fmt-check

echo "== clippy (host, WASM, kernel; warnings are errors) =="
make clippy

echo "== Rust unit and integration tests =="
make test

echo "== fetch proxy tests and clippy =="
make proxy-test

echo "== WebAssembly build and Wasmtime ABI smoke =="
make wasm

echo "== primary GRUB ISO (real grub-mkrescue required) =="
AURORA_REQUIRE_GRUB_MKRESCUE=1 ./os/scripts/build-iso.sh

echo "== QEMU tool availability =="
make qemu-tools

echo "== direct ELF boot =="
python3 os/scripts/qemu-test.py

echo "== primary GRUB ISO boot =="
python3 os/scripts/qemu-test.py --iso

echo "== data-only ISO rejection =="
./os/scripts/test-iso-guard.sh

echo "== forced grub-mkimage + xorriso fallback =="
AURORA_FORCE_GRUB_FALLBACK=1 ./os/scripts/build-iso.sh
python3 os/scripts/qemu-test.py --iso

echo "== restore the primary image =="
env -u AURORA_FORCE_GRUB_FALLBACK AURORA_REQUIRE_GRUB_MKRESCUE=1 ./os/scripts/build-iso.sh
PRIMARY_RESTORED=1

echo "verify: all local gates passed"
