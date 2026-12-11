#!/usr/bin/env python3
"""Fetch the image and QEMU tools without root privileges.

The workshop container has no sudo and no preinstalled GRUB, xorriso, or QEMU.
This script resolves the Ubuntu noble packages and their dependencies from the
official archive, verifies every SHA-256, and extracts them under os/.tools.
Nothing is written outside the repository. CI does not use this path: it
installs the same tools with apt on the runner.
"""
from __future__ import annotations

import argparse
import gzip
import hashlib
import os
import re
import shutil
import subprocess
import urllib.request
from pathlib import Path

ARCHIVE = "https://archive.ubuntu.com/ubuntu/"
INDEXES = (
    "dists/noble/main/binary-amd64/Packages.gz",
    "dists/noble/universe/binary-amd64/Packages.gz",
)
IMAGE_ROOTS = ("grub-common", "grub-pc-bin", "xorriso", "mtools")
QEMU_ROOTS = ("qemu-system-x86", "qemu-system-common", "qemu-system-data")
TOOL_COMMANDS = {
    "image": ("grub-mkrescue", "grub-mkimage", "xorriso"),
    "qemu": ("qemu-system-x86_64",),
    "all": ("grub-mkrescue", "grub-mkimage", "xorriso", "qemu-system-x86_64"),
}


def run(command: list[str], **kwargs) -> subprocess.CompletedProcess:
    return subprocess.run(command, capture_output=True, text=True, **kwargs)


def fetch(url: str, target: Path, timeout: int = 90) -> None:
    """Download to a temporary file, then replace the target atomically."""
    temporary = target.with_name(target.name + ".part")
    try:
        with urllib.request.urlopen(url, timeout=timeout) as response, temporary.open("wb") as output:
            shutil.copyfileobj(response, output)
        os.replace(temporary, target)
    finally:
        if temporary.exists():
            temporary.unlink()


def parse_index(path: Path) -> list[dict[str, str]]:
    data = gzip.decompress(path.read_bytes()).decode("utf-8", "replace")
    packages: list[dict[str, str]] = []
    for stanza in data.split("\n\n"):
        fields: dict[str, str] = {}
        for line in stanza.splitlines():
            if not line or line.startswith(" ") or ":" not in line:
                continue
            key, value = line.split(":", 1)
            fields[key.strip()] = value.strip()
        if "Package" in fields and "Filename" in fields and "SHA256" in fields:
            packages.append(fields)
    return packages


def load_indexes(cache: Path) -> tuple[dict[str, dict[str, str]], dict[str, str]]:
    cache.mkdir(parents=True, exist_ok=True)
    packages: dict[str, dict[str, str]] = {}
    provides: dict[str, str] = {}
    for relative in INDEXES:
        target = cache / Path(relative).name
        if not target.is_file():
            print(f"Fetching package index {relative}", flush=True)
            fetch(ARCHIVE + relative, target)
        for fields in parse_index(target):
            name = fields["Package"]
            packages.setdefault(name, fields)
            for provided in re.split(r",\s*", fields.get("Provides", "")):
                provided_name = re.sub(r"\s*\(.*?\)", "", provided).strip().split(":")[0]
                if provided_name:
                    provides.setdefault(provided_name, name)
    return packages, provides


class Host:
    def __init__(self) -> None:
        self.cache: dict[str, bool] = {}

    def installed(self, name: str) -> bool:
        if name not in self.cache:
            result = run(["dpkg-query", "-W", "-f=${Status}", name])
            self.cache[name] = "install ok installed" in result.stdout
        return self.cache[name]


def dependency_names(fields: dict[str, str]) -> list[str]:
    names: list[str] = []
    for key in ("Pre-Depends", "Depends"):
        for clause in re.split(r",\s*", fields.get(key, "")):
            for alternative in clause.split("|"):
                name = re.sub(r"\s*\(.*?\)", "", alternative).strip().split(":")[0]
                name = name.split("[")[0].strip()
                if name:
                    names.append(name)
    return names


def resolve(
    roots: tuple[str, ...],
    packages: dict[str, dict[str, str]],
    provides: dict[str, str],
    host: Host,
) -> list[dict[str, str]]:
    selected: dict[str, dict[str, str]] = {}
    queue = list(roots)
    while queue:
        name = queue.pop()
        if name in selected:
            continue
        fields = packages.get(name)
        if fields is None:
            provider = provides.get(name)
            if provider is None:
                continue
            name = provider
            fields = packages[name]
            if name in selected:
                continue
        selected[name] = fields
        for dependency in dependency_names(fields):
            if dependency in selected:
                continue
            if host.installed(dependency):
                continue
            provider = dependency if dependency in packages else provides.get(dependency)
            if provider:
                queue.append(provider)
    return [selected[name] for name in sorted(selected)]


def download(fields: dict[str, str], debs: Path) -> Path:
    relative = fields["Filename"]
    destination = debs / Path(relative).name
    if destination.is_file():
        digest = hashlib.sha256(destination.read_bytes()).hexdigest()
        if digest == fields["SHA256"]:
            return destination
        destination.unlink()
    print(f"Fetching {fields['Package']} {fields['Version']}", flush=True)
    fetch(ARCHIVE + relative, destination)
    digest = hashlib.sha256(destination.read_bytes()).hexdigest()
    if digest != fields["SHA256"]:
        destination.unlink()
        raise SystemExit(f"SHA-256 mismatch for {destination.name}")
    return destination


def extract(deb: Path, prefix: Path) -> None:
    result = run(["dpkg-deb", "-x", str(deb), str(prefix)])
    if result.returncode != 0:
        raise SystemExit(f"Could not extract {deb.name}: {result.stderr.strip()}")


def merge_qemu_data(prefix: Path) -> None:
    """QEMU expects SeaBIOS and iPXE blobs in its data directory."""
    destination = prefix / "usr/share/qemu"
    for source in (prefix / "usr/share/seabios", prefix / "usr/lib/ipxe/qemu"):
        if not source.is_dir():
            continue
        for item in source.iterdir():
            target = destination / item.name
            if item.is_file() and not target.exists():
                shutil.copy2(item, target)


def write_env(tools: Path, prefix: Path) -> None:
    env = tools / "env.sh"
    env.write_text(
        "\n".join(
            [
                "#!/usr/bin/env sh",
                "# Generated by os/scripts/fetch-tools.py. Source it, or use make.",
                f'export AURORA_TOOLS_ROOT="{prefix}"',
                f'export PATH="{prefix}/usr/bin:$PATH"',
                'export LD_LIBRARY_PATH="'
                f'{prefix}/usr/lib/x86_64-linux-gnu:'
                f'{prefix}/lib/x86_64-linux-gnu'
                ':${LD_LIBRARY_PATH:-}"',
                f'export GRUB_MODULE_DIR="{prefix}/usr/lib/grub/i386-pc"',
                f'export QEMU_MODULE_DIR="{prefix}/usr/lib/x86_64-linux-gnu/qemu"',
                "",
            ]
        ),
        encoding="utf-8",
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=sorted(TOOL_COMMANDS), default="all")
    parser.add_argument("--tools-dir", type=Path, default=Path(__file__).resolve().parents[1] / ".tools")
    parser.add_argument("--force", action="store_true", help="fetch even when host tools exist")
    args = parser.parse_args()

    required = TOOL_COMMANDS[args.mode]
    tools: Path = args.tools_dir
    prefix = tools / "root"
    local = all((prefix / "usr/bin" / name).is_file() for name in required)
    if not args.force:
        missing = [name for name in required if shutil.which(name) is None]
        if not missing or local:
            if local:
                merge_qemu_data(prefix)
                write_env(tools, prefix)
            where = "workspace prefix" if local else "host"
            print(f"Tools already available in the {where}: {', '.join(required)}")
            return 0

    debs = tools / "debs"
    debs.mkdir(parents=True, exist_ok=True)
    prefix.mkdir(parents=True, exist_ok=True)

    packages, provides = load_indexes(tools / "index")
    roots = tuple(
        package
        for mode in (("image", "qemu") if args.mode == "all" else (args.mode,))
        for package in (IMAGE_ROOTS if mode == "image" else QEMU_ROOTS)
    )
    host = Host()
    selected = resolve(roots, packages, provides, host)
    print(f"Selected {len(selected)} packages for {args.mode} tools", flush=True)
    for fields in selected:
        extract(download(fields, debs), prefix)

    merge_qemu_data(prefix)
    write_env(tools, prefix)
    qemu = prefix / "usr/bin/qemu-system-x86_64"
    print(f"Tools extracted under {prefix}")
    print(f"Use them with: . {tools / 'env.sh'}")
    if qemu.is_file():
        print(f"QEMU: {qemu}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
