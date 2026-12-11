#!/usr/bin/env bash
# Fetch GRUB, xorriso, and QEMU into os/.tools when the host has no root access.
# CI installs these tools with apt; this path is for rootless development images.
set -euo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
OS_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
exec python3 "$SCRIPT_DIR/fetch-tools.py" --tools-dir "${AURORA_TOOLS_DIR:-$OS_ROOT/.tools}" "$@"
