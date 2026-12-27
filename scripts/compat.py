#!/usr/bin/env python3
"""Run CPython's own test modules against rune and CPython and compare outcomes.

rune must support everything CPython supports, so the compatibility gate runs
the same test file under CPython (the oracle) and under rune, classifies each
outcome and fails when a test that CPython passes regresses under rune.
Expected differences are listed explicitly instead of being skipped.
"""

from __future__ import annotations

import argparse
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
TIMEOUT_SECONDS = 120

# Tests known to differ from CPython, with the rune outcome measured on the
# baseline date. A test that starts matching must be removed from this list.
EXPECTED_DIFFERENCES: dict[str, str] = {}

DEFAULT_TESTS = [
    "test_bisect",
    "test_bool",
    "test_collections",
    "test_dict",
    "test_fnmatch",
    "test_funcattrs",
    "test_list",
    "test_operator",
    "test_set",
    "test_sort",
    "test_str",
    "test_textwrap",
    "test_tuple",
]


def classify(returncode: int, output: str) -> str:
    if returncode == 0:
        return "ok"
    if "panicked at" in output:
        return "panic"
    if returncode < 0:
        return f"signal{-returncode}"
    if returncode == 1:
        return "fail"
    return f"exit{returncode}"


def run(command: list[str], env: dict[str, str]) -> str:
    try:
        result = subprocess.run(
            command,
            env=env,
            capture_output=True,
            text=True,
            timeout=TIMEOUT_SECONDS,
            check=False,
        )
    except subprocess.TimeoutExpired:
        return "timeout"
    return classify(result.returncode, result.stdout + result.stderr)


def environment(lib: pathlib.Path) -> dict[str, str]:
    env = dict(os.environ)
    env["PYTHONPATH"] = str(lib)
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    return env


def measure(
    names: list[str],
    lib: pathlib.Path,
    rune: pathlib.Path,
    fallback: bool,
) -> list[tuple[str, str, str]]:
    env = environment(lib)
    command = [str(rune)]
    if fallback:
        command.append("--fallback")
    rows = []
    for name in names:
        source = lib / "test" / f"{name}.py"
        if not source.is_file():
            print(f"missing: {source}", file=sys.stderr)
            continue
        cpython = run([sys.executable, str(source)], env)
        under_rune = run(command + [str(source)], env)
        rows.append((name, cpython, under_rune))
    return rows


def report(rows: list[tuple[str, str, str]]) -> int:
    regressions = 0
    for name, cpython, under_rune in rows:
        expected = EXPECTED_DIFFERENCES.get(name, cpython)
        status = "match" if under_rune == expected else "REGRESSION"
        if under_rune != expected:
            regressions += 1
        print(f"{name:24} cpython={cpython:8} rune={under_rune:8} {status}")
    matched = sum(1 for name, cpython, under_rune in rows if under_rune == EXPECTED_DIFFERENCES.get(name, cpython))
    print(f"compatibility: {matched}/{len(rows)} tests match CPython, {regressions} regressions")
    return 1 if regressions else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("names", nargs="*", default=DEFAULT_TESTS)
    parser.add_argument(
        "--lib",
        type=pathlib.Path,
        default=ROOT / "tmp/cpython-src/Lib",
        help="CPython Lib directory that contains test/",
    )
    parser.add_argument("--rune", type=pathlib.Path, default=ROOT / "target/debug/rune")
    parser.add_argument("--fallback", action="store_true", help="run rune with --fallback")
    options = parser.parse_args()
    return report(measure(options.names, options.lib, options.rune, options.fallback))


if __name__ == "__main__":
    sys.exit(main())
