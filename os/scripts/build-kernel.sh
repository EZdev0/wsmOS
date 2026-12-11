#!/usr/bin/env bash
# Build the freestanding x86_64 kernel and make a Multiboot-loadable ELF32 image.
set -euo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
OS_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
cd "$OS_ROOT"

. "$HOME/.cargo/env" 2>/dev/null || true
command -v objcopy >/dev/null || { echo 'objcopy is required to package the Multiboot image' >&2; exit 1; }

cargo build -p aurora-kernel --release --target x86_64-unknown-none
ELF64="target/x86_64-unknown-none/release/aurora-kernel"
mkdir -p dist
# QEMU's direct -kernel loader and GRUB's Multiboot 1 loader require the
# 32-bit ELF container. The kernel is linked below 4 GiB; code remains x86_64.
objcopy -O elf32-i386 "$ELF64" dist/aurora-kernel.elf
if command -v grub-file >/dev/null; then
  grub-file --is-x86-multiboot dist/aurora-kernel.elf
fi
printf 'Built %s (%s bytes)\n' "$OS_ROOT/dist/aurora-kernel.elf" "$(wc -c < dist/aurora-kernel.elf)"
