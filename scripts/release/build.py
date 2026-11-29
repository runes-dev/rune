import argparse
import pathlib
import subprocess

from . import installer, targets

ROOT = pathlib.Path(__file__).resolve().parents[2]


def command(target: targets.Target) -> list[str]:
    return ["cargo", "build", "--release", "--target", target.triple]


def binary_path(root: pathlib.Path, target: targets.Target) -> pathlib.Path:
    name = installer.binary_name(target.os)
    return pathlib.Path(root) / "target" / target.triple / "release" / name


def alias_path(root: pathlib.Path, target: targets.Target) -> pathlib.Path:
    return binary_path(root, target).with_name(installer.alias_name(target.os))


def stage_binary_name(target: targets.Target) -> str:
    return f"bin/{installer.binary_name(target.os)}"


def stage_alias_name(target: targets.Target) -> str:
    return f"bin/{installer.alias_name(target.os)}"


def main() -> None:
    parser = argparse.ArgumentParser(description="Build the release binary for one target")
    parser.add_argument("--target", required=True)
    arguments = parser.parse_args()
    target = targets.by_triple(arguments.target)
    subprocess.run(command(target), cwd=ROOT, check=True)
    print(f"built {target.triple}")


if __name__ == "__main__":
    main()
