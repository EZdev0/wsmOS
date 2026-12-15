#!/usr/bin/env bash
# Build the Rust-only core as a host-neutral WebAssembly C-ABI module.
set -euo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
OS_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
cd "$OS_ROOT"

. "$HOME/.cargo/env" 2>/dev/null || true
RUSTFLAGS='-C target-feature=+simd128 -C link-arg=--allow-undefined --cfg getrandom_backend="custom"' \
  cargo build --release --target wasm32-unknown-unknown -p aurora-wasm

OUT="target/wasm32-unknown-unknown/release/aurora_wasm.wasm"
mkdir -p dist
cp "$OUT" dist/aurora.wasm
printf 'Built %s (%s bytes)\n' "$OS_ROOT/dist/aurora.wasm" "$(wc -c < dist/aurora.wasm)"
