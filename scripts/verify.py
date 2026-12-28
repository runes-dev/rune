#!/usr/bin/env python3
"""Run the repository gates with no external Python dependencies."""

from __future__ import annotations

import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
FORBIDDEN = {
    "\u2013",
    "\u2014",
    "\u2192",
    "\u2190",
    "\u2026",
    "\u2018",
    "\u2019",
    "\u201c",
    "\u201d",
    "\u2022",
    "\u00b7",
    "\u2713",
    "\u26a0",
    "\u2500",
    "\u2502",
    "\u00a0",
    "\u200b",
}
SUFFIXES = {".md", ".py", ".rs", ".sh", ".ps1", ".toml", ".json", ".yml", ".yaml"}
ROOT_MODULES = {"lib.rs", "main.rs", "rx.rs"}
MAX_SOURCE_LINES = 1000
FORBIDDEN_HELPER_IMPORTS = ("crate::core", "crate::engine", "crate::project", "crate::cli")


def main() -> int:
    commands = [
        ["cargo", "fmt", "--check"],
        ["cargo", "test"],
        ["cargo", "build", "--release"],
        [sys.executable, "-m", "unittest", "discover", "-s", "tests/release", "-v"],
    ]
    for command in commands:
        run(command)
    check_characters()
    check_attribution()
    check_source_layout()
    check_source_size()
    check_helper_boundaries()
    print("verify: ok")
    return 0


def run(command: list[str]) -> None:
    print("+ " + " ".join(command))
    result = subprocess.run(command, cwd=ROOT, check=False)
    if result.returncode != 0:
        raise SystemExit(f"gate failed: {' '.join(command)}")


def tracked_files() -> list[str]:
    result = subprocess.run(
        ["git", "ls-files"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    return result.stdout.splitlines()


def check_characters() -> None:
    print("+ character check")
    offenders: list[str] = []
    for name in tracked_files():
        path = ROOT / name
        if (path.suffix not in SUFFIXES and not name.startswith(".githooks/")) or not path.is_file():
            continue
        text = path.read_text(encoding="utf-8")
        for number, line in enumerate(text.splitlines(), 1):
            for character in FORBIDDEN:
                if character in line:
                    offenders.append(f"{name}:{number}: U+{ord(character):04X}")
    if offenders:
        raise SystemExit("forbidden characters:\n" + "\n".join(offenders))


def check_attribution() -> None:
    print("+ attribution check")
    result = subprocess.run(
        ["git", "log", "--format=%an%n%ae%n%B"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    denied = ["claude", "codebuff", "freebuff", "opencode", "qoder", "copilot", "cursor"]
    lowered = result.stdout.lower()
    for name in denied:
        if name in lowered:
            raise SystemExit(f"AI tool attribution found: {name}")


def source_files() -> list[pathlib.Path]:
    return sorted((ROOT / "src").rglob("*.rs"))


def flat_source_files(names: list[str]) -> list[str]:
    return [
        name
        for name in names
        if len(pathlib.PurePosixPath(name).parts) < 3
        and pathlib.PurePosixPath(name).name not in ROOT_MODULES
    ]


def oversized_source_files(sources: dict[str, str], limit: int = MAX_SOURCE_LINES) -> list[str]:
    return [name for name, text in sources.items() if len(text.splitlines()) > limit]


def leaking_helper_files(sources: dict[str, str]) -> list[str]:
    return [
        name
        for name, text in sources.items()
        if any(word in text for word in FORBIDDEN_HELPER_IMPORTS)
    ]


def check_source_layout() -> None:
    print("+ source layout check")
    names = [str(path.relative_to(ROOT / "src")) for path in source_files()]
    offenders = flat_source_files(names)
    if offenders:
        raise SystemExit("source files need nested directories: " + ", ".join(offenders))


def check_source_size() -> None:
    print("+ source size check")
    sources = {
        str(path.relative_to(ROOT / "src")): path.read_text(encoding="utf-8")
        for path in source_files()
    }
    offenders = oversized_source_files(sources)
    if offenders:
        raise SystemExit("source files over 1000 lines: " + ", ".join(offenders))


def check_helper_boundaries() -> None:
    print("+ helper boundary check")
    helpers = ROOT / "src" / "helpers"
    sources = {
        str(path.relative_to(ROOT / "src")): path.read_text(encoding="utf-8")
        for path in sorted(helpers.rglob("*.rs"))
    }
    offenders = leaking_helper_files(sources)
    if offenders:
        raise SystemExit("helpers depend on a domain: " + ", ".join(offenders))


if __name__ == "__main__":
    sys.exit(main())
