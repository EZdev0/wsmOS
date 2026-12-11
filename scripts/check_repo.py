#!/usr/bin/env python3
"""Repository integrity checks for documentation, manifests, workflows, and language scope."""
from __future__ import annotations

import re
import sys
import tomllib
from pathlib import Path
from urllib.parse import unquote, urlparse

try:
    import yaml
except ImportError as exc:  # pragma: no cover - exercised in a minimal developer environment
    raise SystemExit("PyYAML is required: python -m pip install -r tools/requirements.txt") from exc

ROOT = Path(__file__).resolve().parents[1]
SKIP_DIRS = {
    ".git",
    ".venv",
    "__pycache__",
    "target",
    "dist",
    "build",
    "node_modules",
    ".cache",
}
REQUIRED_FILES = (
    "README.md",
    "AGENTS.md",
    "Makefile",
    ".gitignore",
    ".github/workflows/ci.yml",
    "docs/ARCHITECTURE.md",
    "docs/BOOTING.md",
    "docs/REFERENCE_REVIEW.md",
    "docs/ROADMAP.md",
    "docs/TESTING.md",
    "os/Cargo.toml",
    "os/crates/aurora/src/desktop.rs",
    "os/crates/aurora-kernel/src/main.rs",
    "os/scripts/build-iso.sh",
    "os/tests/wasm_smoke.py",
)
JS_SOURCE_SUFFIXES = {".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx"}
MARKDOWN_LINK = re.compile(r"!?\[[^\]]*\]\(([^)]+)\)")


def files_under(root: Path):
    for path in root.rglob("*"):
        if any(part in SKIP_DIRS for part in path.parts):
            continue
        if path.is_file():
            yield path


def check_required_files(errors: list[str]) -> None:
    for relative in REQUIRED_FILES:
        if not (ROOT / relative).is_file():
            errors.append(f"required file is missing: {relative}")


def check_markdown(errors: list[str]) -> int:
    markdown = [path for path in files_under(ROOT) if path.suffix.lower() == ".md"]
    for path in markdown:
        relative = path.relative_to(ROOT)
        content = path.read_text(encoding="utf-8")
        if content and not content.endswith("\n"):
            errors.append(f"Markdown file must end with a newline: {relative}")
        for match in MARKDOWN_LINK.finditer(content):
            destination = match.group(1).strip().split(maxsplit=1)[0].strip("<>")
            parsed = urlparse(destination)
            if parsed.scheme or destination.startswith("//") or destination.startswith("#"):
                continue
            local_path = unquote(parsed.path)
            if not local_path:
                continue
            target = (path.parent / local_path).resolve()
            if not target.exists():
                errors.append(f"broken Markdown link in {relative}: {destination}")
    return len(markdown)


def check_toml(errors: list[str]) -> int:
    manifests = [path for path in files_under(ROOT) if path.name == "Cargo.toml" or path.name == "Cargo.lock"]
    for path in manifests:
        try:
            parsed = tomllib.loads(path.read_text(encoding="utf-8"))
        except (tomllib.TOMLDecodeError, OSError) as exc:
            errors.append(f"invalid TOML in {path.relative_to(ROOT)}: {exc}")
            continue
        if path.name == "Cargo.toml" and path == ROOT / "os/Cargo.toml":
            for member in parsed.get("workspace", {}).get("members", []):
                if not (path.parent / member / "Cargo.toml").is_file():
                    errors.append(f"workspace member has no Cargo.toml: {member}")
    return len(manifests)


def check_yaml(errors: list[str]) -> int:
    workflows = [path for path in files_under(ROOT) if path.suffix.lower() in {".yml", ".yaml"}]
    for path in workflows:
        try:
            data = yaml.safe_load(path.read_text(encoding="utf-8"))
        except (yaml.YAMLError, OSError) as exc:
            errors.append(f"invalid YAML in {path.relative_to(ROOT)}: {exc}")
            continue
        if not isinstance(data, dict):
            errors.append(f"YAML document must contain a mapping: {path.relative_to(ROOT)}")
    return len(workflows)


def check_language_scope(errors: list[str]) -> int:
    sources = [path for path in files_under(ROOT) if path.suffix.lower() in JS_SOURCE_SUFFIXES]
    for path in sources:
        errors.append(f"JavaScript/TypeScript source is outside the Rust-only scope: {path.relative_to(ROOT)}")
    if (ROOT / "package.json").exists():
        errors.append("unexpected package.json at repository root; runtime/build must stay Rust/Python-only")
    if not (ROOT / "os/crates/aurora-wasm/Cargo.toml").is_file():
        errors.append("the host-neutral Rust WebAssembly crate is missing")
    return len(sources)


def main() -> int:
    errors: list[str] = []
    check_required_files(errors)
    markdown_count = check_markdown(errors)
    toml_count = check_toml(errors)
    yaml_count = check_yaml(errors)
    js_count = check_language_scope(errors)

    if errors:
        print(f"Repository checks failed ({len(errors)} issue(s)):")
        for error in errors:
            print(f"- {error}")
        return 1

    print(
        "Repository checks passed: "
        f"{markdown_count} Markdown files, {toml_count} TOML files, "
        f"{yaml_count} YAML workflow/config files, {js_count} JavaScript/TypeScript files."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
