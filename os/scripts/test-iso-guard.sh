#!/usr/bin/env bash
# Regression test for the ISO boot-record guard: a data-only ISO must fail.
set -euo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
OS_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
cd "$OS_ROOT"

if [ -z "${GRUB_ROOT:-}" ] && [ -f "$OS_ROOT/.tools/env.sh" ]; then
  # shellcheck disable=SC1091
  . "$OS_ROOT/.tools/env.sh"
fi

if [ -n "${GRUB_ROOT:-}" ]; then
  PATH="$GRUB_ROOT/bin:$PATH"
  parent="$(cd -- "$GRUB_ROOT/.." && pwd)"
  export LD_LIBRARY_PATH="$parent/lib/x86_64-linux-gnu:$parent/usr/lib/x86_64-linux-gnu:${LD_LIBRARY_PATH:-}"
fi
command -v xorriso >/dev/null 2>&1 || {
  echo 'error: xorriso is required for the data-only ISO test' >&2
  exit 1
}

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/tree"
printf 'This ISO intentionally has no boot record.\n' > "$TMP/tree/README"
xorriso -as mkisofs -o "$TMP/data-only.iso" "$TMP/tree" >/dev/null

if "$SCRIPT_DIR/build-iso.sh" --check-iso "$TMP/data-only.iso" 2>&1; then
  echo 'error: the ISO guard accepted a data-only image' >&2
  exit 1
fi
echo 'ISO guard rejected the data-only image'
