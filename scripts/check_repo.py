#!/usr/bin/env python3
"""Repository integrity checks for documentation, manifests, workflows, and language scope."""
from __future__ import annotations

import os
import re
import shutil
import subprocess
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
    ".tools",
}
REQUIRED_FILES = (
    "README.md",
    "AGENTS.md",
    "Makefile",
    ".gitignore",
    ".github/workflows/ci.yml",
    "docs/ARCHITECTURE.md",
    "docs/BOOTING.md",
    "docs/CI.md",
    "docs/ERRORS_AND_FIXES.md",
    "docs/REFERENCE_REVIEW.md",
    "docs/ROADMAP.md",
    "docs/STATUS.md",
    "docs/TESTING.md",
    "os/Cargo.toml",
    "os/crates/aurora/src/desktop.rs",
    "os/crates/aurora-kernel/src/main.rs",
    "os/scripts/build-iso.sh",
    "os/tests/wasm_smoke.py",
)
JS_SOURCE_SUFFIXES = {".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx"}
MARKDOWN_LINK = re.compile(r"!?\[[^\]]*\]\(([^)]+)\)")
UNPINNED_ACTION = re.compile(r"^[\w.-]+/[\w.-]+@(?:main|master)$")


class UniqueKeyLoader(yaml.SafeLoader):
    """SafeReader that rejects duplicate mapping keys instead of hiding them."""

    def construct_mapping(self, node, deep=False):
        mapping = {}
        for key_node, value_node in node.value:
            key = self.construct_object(key_node, deep=deep)
            if key in mapping:
                raise yaml.constructor.ConstructorError(
                    "while constructing a mapping",
                    node.start_mark,
                    f"found duplicate key {key!r}",
                    key_node.start_mark,
                )
            mapping[key] = self.construct_object(value_node, deep=deep)
        return mapping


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


def check_workflow_structure(path: Path, data: dict, errors: list[str]) -> None:
    relative = path.relative_to(ROOT)
    if not isinstance(data.get("name"), str) or not data["name"].strip():
        errors.append(f"workflow has no name: {relative}")
    # PyYAML resolves the YAML 1.1 key `on` to the boolean True.
    if "on" not in data and True not in data:
        errors.append(f"workflow has no trigger (`on`): {relative}")
    jobs = data.get("jobs")
    if not isinstance(jobs, dict) or not jobs:
        errors.append(f"workflow has no jobs mapping: {relative}")
        return
    for job_name, job in jobs.items():
        if not isinstance(job, dict):
            errors.append(f"workflow job {job_name!r} is not a mapping: {relative}")
            continue
        if "uses" in job:
            continue  # reusable workflow call
        if "runs-on" not in job:
            errors.append(f"workflow job {job_name!r} has no runs-on: {relative}")
        steps = job.get("steps")
        if not isinstance(steps, list) or not steps:
            errors.append(f"workflow job {job_name!r} has no steps: {relative}")
            continue
        for index, step in enumerate(steps, start=1):
            if not isinstance(step, dict):
                errors.append(f"workflow job {job_name!r} step {index} is not a mapping: {relative}")
                continue
            if "uses" not in step and "run" not in step:
                errors.append(f"workflow job {job_name!r} step {index} has neither uses nor run: {relative}")
            uses = step.get("uses")
            if isinstance(uses, str) and UNPINNED_ACTION.match(uses):
                errors.append(f"workflow action must be pinned to a version, not a branch: {uses} in {relative}")


def check_yaml(errors: list[str]) -> int:
    workflows = [path for path in files_under(ROOT) if path.suffix.lower() in {".yml", ".yaml"}]
    for path in workflows:
        relative = path.relative_to(ROOT)
        try:
            data = yaml.load(path.read_text(encoding="utf-8"), Loader=UniqueKeyLoader)
        except (yaml.YAMLError, OSError) as exc:
            errors.append(f"invalid YAML in {relative}: {exc}")
            continue
        if not isinstance(data, dict):
            errors.append(f"YAML document must contain a mapping: {relative}")
            continue
        if relative.parts[:2] == (".github", "workflows"):
            check_workflow_structure(path, data, errors)
    return len(workflows)


def check_shell_scripts(errors: list[str]) -> int:
    scripts = [path for path in files_under(ROOT) if path.suffix.lower() == ".sh"]
    bash = shutil.which("bash")
    if not bash:
        errors.append("bash is required to syntax-check shell scripts")
        return len(scripts)
    for path in scripts:
        relative = path.relative_to(ROOT)
        if not os.access(path, os.X_OK):
            errors.append(f"shell script is not executable: {relative}")
        result = subprocess.run([bash, "-n", str(path)], capture_output=True, text=True)
        if result.returncode != 0:
            detail = result.stderr.strip() or "unknown error"
            errors.append(f"bash syntax error in {relative}: {detail}")
    return len(scripts)


def check_python_sources(errors: list[str]) -> int:
    sources = [path for path in files_under(ROOT) if path.suffix.lower() == ".py"]
    for path in sources:
        try:
            compile(path.read_text(encoding="utf-8"), str(path), "exec")
        except (SyntaxError, UnicodeDecodeError) as exc:
            errors.append(f"Python syntax error in {path.relative_to(ROOT)}: {exc}")
    return len(sources)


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
    shell_count = check_shell_scripts(errors)
    python_count = check_python_sources(errors)
    js_count = check_language_scope(errors)

    if errors:
        print(f"Repository checks failed ({len(errors)} issue(s)):")
        for error in errors:
            print(f"- {error}")
        return 1

    print(
        "Repository checks passed: "
        f"{markdown_count} Markdown files, {toml_count} TOML files, "
        f"{yaml_count} YAML workflow/config files, {shell_count} shell scripts, "
        f"{python_count} Python files, {js_count} JavaScript/TypeScript files."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
