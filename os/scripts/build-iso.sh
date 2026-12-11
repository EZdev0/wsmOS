#!/usr/bin/env bash
# Package the Multiboot kernel as a bootable BIOS ISO image.
set -euo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
OS_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
cd "$OS_ROOT"

command -v grub-mkrescue >/dev/null || { echo 'grub-mkrescue is required (install GRUB tools and xorriso)' >&2; exit 1; }
command -v xorriso >/dev/null || { echo 'xorriso is required by grub-mkrescue' >&2; exit 1; }

"$SCRIPT_DIR/build-kernel.sh"
STAGING="$(mktemp -d)"
trap 'rm -rf "$STAGING"' EXIT
mkdir -p "$STAGING/boot/grub"
cp dist/aurora-kernel.elf "$STAGING/boot/aurora-kernel.elf"
cat > "$STAGING/boot/grub/grub.cfg" <<'GRUB'
set timeout=0
set default=0

menuentry "wsmOS Aurora" {
    multiboot /boot/aurora-kernel.elf
    boot
}
GRUB

grub-mkrescue -o dist/aurora.iso "$STAGING"
printf 'Built %s (%s bytes)\n' "$OS_ROOT/dist/aurora.iso" "$(wc -c < dist/aurora.iso)"
