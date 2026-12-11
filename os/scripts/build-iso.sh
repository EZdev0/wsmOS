#!/usr/bin/env bash
# Package the Multiboot kernel as a bootable BIOS ISO image.
#
# Two GRUB assembly paths are supported:
#   1. the host's grub-mkrescue, when it produces a real El Torito image;
#   2. a self-contained grub-mkimage + xorriso assembly, which is used when
#      grub-mkrescue is missing, fails, or emits a data-only ISO because its
#      modules are installed under a different prefix.
#
# The final image is always checked for an El Torito boot record. A build that
# cannot produce one fails instead of publishing a file that firmware cannot
# boot.
set -euo pipefail
export LC_ALL=C
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
CALLER_DIR="$(pwd)"
OS_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
cd "$OS_ROOT"
ISO="$OS_ROOT/dist/aurora.iso"

# The rootless workshop prefix is optional. An explicit GRUB_ROOT always wins,
# so a documented relocated prefix is never silently replaced by os/.tools.
if [ -z "${GRUB_ROOT:-}" ] && [ -f "$OS_ROOT/.tools/env.sh" ]; then
  # shellcheck disable=SC1091
  . "$OS_ROOT/.tools/env.sh"
fi

usage() {
  cat >&2 <<'USAGE'
usage: build-iso.sh [--check-iso PATH]

  --check-iso PATH   validate that PATH has an El Torito boot record and exit
USAGE
}

setup_grub() {
  local prefix="${GRUB_ROOT:-}"
  local candidate mkimage parent libs lib

  # A normal install is on PATH. For relocated/extracted GRUB trees, accept
  # GRUB_ROOT, derive the prefix from grub-mkimage on PATH, or try a small set
  # of development prefixes. A prefix contains bin/grub-mkimage and
  # lib/grub/i386-pc.
  if [ -z "$prefix" ]; then
    mkimage="$(command -v grub-mkimage 2>/dev/null || true)"
    if [ -n "$mkimage" ]; then
      candidate="$(cd -- "$(dirname -- "$mkimage")/.." && pwd)"
      if [ -d "$candidate/lib/grub/i386-pc" ]; then
        prefix="$candidate"
      fi
    fi
  fi
  if [ -z "$prefix" ] && ! command -v grub-mkimage >/dev/null 2>&1; then
    for candidate in /tmp/grub-root/usr "$HOME/.local/grub/usr" /opt/grub/usr; do
      if [ -x "$candidate/bin/grub-mkimage" ] && [ -d "$candidate/lib/grub/i386-pc" ]; then
        prefix="$candidate"
        break
      fi
    done
  fi

  if [ -n "$prefix" ]; then
    [ -x "$prefix/bin/grub-mkimage" ] || {
      echo "error: GRUB_ROOT=$prefix does not contain bin/grub-mkimage" >&2
      exit 1
    }
    [ -d "$prefix/lib/grub/i386-pc" ] || {
      echo "error: GRUB_ROOT=$prefix does not contain lib/grub/i386-pc" >&2
      exit 1
    }
    PATH="$prefix/bin:$PATH"
    parent="$(cd -- "$prefix/.." && pwd)"
    libs=""
    for lib in "$parent/lib/x86_64-linux-gnu" "$parent/usr/lib/x86_64-linux-gnu"; do
      [ -d "$lib" ] && libs="${lib}:${libs}"
    done
    if [ -n "$libs" ]; then
      export LD_LIBRARY_PATH="${libs}${LD_LIBRARY_PATH:-}"
    fi
    # An explicit GRUB_ROOT owns its module tree. Do not let a previously
    # sourced os/.tools environment silently redirect -d to a different prefix.
    if [ -n "${GRUB_ROOT:-}" ]; then
      GRUB_MODULE_DIR="$prefix/lib/grub/i386-pc"
    else
      GRUB_MODULE_DIR="${GRUB_MODULE_DIR:-$prefix/lib/grub/i386-pc}"
    fi
    echo "Using GRUB prefix: $prefix" >&2
  else
    GRUB_MODULE_DIR="${GRUB_MODULE_DIR:-/usr/lib/grub/i386-pc}"
  fi

  export PATH
  export GRUB_MODULE_DIR
}

require_tool() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "error: $1 is required for the ISO build" >&2
    exit 1
  }
}

iso_has_el_torito() {
  local iso="$1" report line
  [ -f "$iso" ] || return 1
  # xorriso writes its report to stderr. Capture it before matching: piping
  # into `grep -q` would close the pipe early and make `pipefail` reject a
  # valid image with SIGPIPE. Match on one line: a data-only MBR ISO can also
  # contain the strings "Boot record" and "El Torito" in separate notes.
  report="$(xorriso -indev "$iso" -report_el_torito plain 2>&1 || true)"
  while IFS= read -r line; do
    case "$line" in
      "Boot record"*"El Torito"*) return 0 ;;
    esac
  done <<< "$report"
  return 1
}

guard_iso() {
  local iso="$1"
  if [ ! -f "$iso" ]; then
    echo "error: ISO not found: $iso" >&2
    return 1
  fi
  if ! iso_has_el_torito "$iso"; then
    echo "error: $iso has no El Torito boot record; refusing to publish a data-only image" >&2
    return 1
  fi
  echo "ISO check: El Torito boot record present"
}

if [ "${1:-}" = "--check-iso" ]; then
  [ "$#" -eq 2 ] || {
    usage
    exit 2
  }
  setup_grub
  require_tool xorriso
  case "$2" in
    /*) check_iso="$2" ;;
    *) check_iso="$CALLER_DIR/$2" ;;
  esac
  guard_iso "$check_iso"
  exit 0
fi

[ "$#" -eq 0 ] || {
  usage
  exit 2
}

setup_grub
require_tool xorriso

"$SCRIPT_DIR/build-kernel.sh"

STAGING="$(mktemp -d)"
RESCUE_LOG="$(mktemp)"
trap 'rm -rf "$STAGING" "$RESCUE_LOG"' EXIT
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

GRUB_PATH=""
if [ "${AURORA_FORCE_GRUB_FALLBACK:-0}" = "1" ]; then
  echo "Forcing the self-contained GRUB fallback (AURORA_FORCE_GRUB_FALLBACK=1)."
fi
if [ "${AURORA_FORCE_GRUB_FALLBACK:-0}" != "1" ] && command -v grub-mkrescue >/dev/null 2>&1; then
  rm -f "$ISO"
  # grub-mkrescue can exit successfully while producing a data-only ISO when
  # its platform modules are not at the compiled-in prefix. Validate the
  # result before accepting this path.
  # -d is required when GRUB is extracted under a non-default prefix. With a
  # normal install GRUB_MODULE_DIR is /usr/lib/grub/i386-pc, so this is safe.
  grub-mkrescue -d "$GRUB_MODULE_DIR" -o "$ISO" "$STAGING" >"$RESCUE_LOG" 2>&1 || true
  if iso_has_el_torito "$ISO"; then
    GRUB_PATH="grub-mkrescue"
  else
    echo "warning: grub-mkrescue did not produce a bootable El Torito ISO; using the self-contained grub-mkimage + xorriso path" >&2
    if [ -s "$RESCUE_LOG" ]; then
      # Keep the failure useful: locale warnings are common, the command error
      # is near the end. Do not hide the reason for a data-only image.
      grep -v 'cannot open.*LC_MESSAGES/grub.mo' "$RESCUE_LOG" | tail -n 25 >&2 || true
    fi
  fi
fi

if [ -z "$GRUB_PATH" ]; then
  # Remove the data-only grub-mkrescue output before checking fallback tools, so
  # a failed fallback can never leave a non-bootable dist/aurora.iso behind.
  rm -f "$ISO"
  require_tool grub-mkimage
  [ -d "$GRUB_MODULE_DIR" ] || {
    echo "error: GRUB module directory not found: $GRUB_MODULE_DIR" >&2
    exit 1
  }
  echo "Using self-contained GRUB assembly (grub-mkimage + xorriso)."
  grub-mkimage \
    -O i386-pc-eltorito \
    -o "$STAGING/boot/grub/eltorito.img" \
    -p /boot/grub \
    -d "$GRUB_MODULE_DIR" \
    biosdisk part_msdos iso9660 multiboot normal configfile search
  xorriso -as mkisofs \
    -o "$ISO" \
    -b boot/grub/eltorito.img \
    -no-emul-boot \
    -boot-load-size 4 \
    -boot-info-table \
    --grub2-boot-info \
    -V AURORA \
    "$STAGING" || {
      rm -f "$ISO"
      echo "error: xorriso failed to assemble the fallback ISO" >&2
      exit 1
    }
  GRUB_PATH="grub-mkimage+xorriso"
fi

if [ "${AURORA_REQUIRE_GRUB_MKRESCUE:-0}" = "1" ] && [ "$GRUB_PATH" != "grub-mkrescue" ]; then
  echo "error: AURORA_REQUIRE_GRUB_MKRESCUE=1 but the build used $GRUB_PATH" >&2
  rm -f "$ISO"
  exit 1
fi

if ! guard_iso "$ISO"; then
  rm -f "$ISO"
  exit 1
fi

printf 'Built %s (%s bytes); GRUB path: %s\n' \
  "$ISO" "$(wc -c < "$ISO")" "$GRUB_PATH"
