import argparse
import hashlib
import pathlib
import platform
import shutil
import tarfile
import urllib.request
from dataclasses import dataclass

from . import targets

VERSION = "3.14.10"
RELEASE = "20261201"
BASE_URL = "https://github.com/astral-sh/python-build-standalone/releases/download"
MARKER = ".runtime-version"

ASSETS = {
    "x86_64-unknown-linux-gnu": (
        "cpython-3.14.10+20261201-x86_64-unknown-linux-gnu-install_only_stripped.tar.gz",
        "5fb0ad8fb10728de5e0edc7d70b816263cbeed6760cea9d0bcd9846fd2039589",
    ),
    "x86_64-apple-darwin": (
        "cpython-3.14.10+20261201-x86_64-apple-darwin-install_only_stripped.tar.gz",
        "644e71fbc22f61118444e0efaa3a20ef1d427c4ebe345916acded7f02f44d8ad",
    ),
    "aarch64-apple-darwin": (
        "cpython-3.14.10+20261201-aarch64-apple-darwin-install_only_stripped.tar.gz",
        "3106ec6408d5b9ebbb759ca09a1206e5191223d571af57de5fb34fe8c30fa703",
    ),
    "x86_64-pc-windows-msvc": (
        "cpython-3.14.10+20261201-x86_64-pc-windows-msvc-install_only_stripped.tar.gz",
        "9da2532eff1a9e6615487c342e62dfc023ade01e7c1d55e87ad68b2a034599d3",
    ),
}


@dataclass(frozen=True)
class Bundle:
    target: targets.Target
    asset: str
    digest: str


BUNDLES = {
    triple: Bundle(targets.by_triple(triple), asset, digest)
    for triple, (asset, digest) in ASSETS.items()
}


def bundle_for(target: targets.Target) -> Bundle:
    return BUNDLES[target.triple]


def url(asset: str, base_url: str = BASE_URL) -> str:
    return f"{base_url.rstrip('/')}/{RELEASE}/{asset}"


def python_path(target: targets.Target) -> pathlib.Path:
    if target.os == "windows":
        return pathlib.Path("python.exe")
    return pathlib.Path("bin/python3")


def cache_dir(root: pathlib.Path, target: targets.Target) -> pathlib.Path:
    return pathlib.Path(root) / "target" / "runtime-cache" / target.triple


def installed(directory: pathlib.Path, target: targets.Target) -> bool:
    directory = pathlib.Path(directory)
    marker = directory / MARKER
    if not marker.is_file() or marker.read_text(encoding="utf-8").strip() != VERSION:
        return False
    return (directory / python_path(target)).is_file()


def ensure(
    root: pathlib.Path, target: targets.Target, base_url: str = BASE_URL
) -> pathlib.Path:
    directory = cache_dir(root, target)
    if installed(directory, target):
        return directory
    install(bundle_for(target), base_url, directory)
    return directory


def download(url: str, destination: pathlib.Path) -> str:
    digest = hashlib.sha256()
    with urllib.request.urlopen(url, timeout=120) as response:
        with destination.open("wb") as handle:
            while True:
                chunk = response.read(1024 * 1024)
                if not chunk:
                    break
                handle.write(chunk)
                digest.update(chunk)
    return digest.hexdigest()


def extract(archive: pathlib.Path, directory: pathlib.Path) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    with tarfile.open(archive, "r:gz") as contents:
        contents.extractall(directory, filter="data")


def install(bundle: Bundle, base_url: str, destination: pathlib.Path) -> None:
    destination = pathlib.Path(destination)
    destination.parent.mkdir(parents=True, exist_ok=True)
    temporary = destination.with_name(destination.name + ".tmp")
    shutil.rmtree(temporary, ignore_errors=True)
    temporary.mkdir(parents=True)
    try:
        archive = temporary / "runtime.tar.gz"
        digest = download(url(bundle.asset, base_url), archive)
        if digest != bundle.digest:
            raise ValueError(
                f"runtime checksum mismatch for {bundle.asset}: "
                f"expected {bundle.digest}, got {digest}"
            )
        extract(archive, temporary / "extracted")
        source = temporary / "extracted" / "python"
        if not source.is_dir():
            raise ValueError(f"runtime archive {bundle.asset} has no python directory")
        executable = source / python_path(bundle.target)
        if not executable.is_file():
            raise ValueError(
                f"runtime archive {bundle.asset} has no {python_path(bundle.target)}"
            )
        source.joinpath(MARKER).write_text(VERSION + "\n", encoding="utf-8")
        if destination.exists():
            shutil.rmtree(destination)
        shutil.move(str(source), str(destination))
    finally:
        shutil.rmtree(temporary, ignore_errors=True)


def loader_libraries(directory: pathlib.Path, target: targets.Target) -> list[pathlib.Path]:
    """The shared libraries the Windows loader must find next to the binary."""
    if target.os != "windows":
        return []
    return sorted(pathlib.Path(directory).glob("*.dll"))


def stage(source: pathlib.Path, destination: pathlib.Path, target: targets.Target) -> None:
    source = pathlib.Path(source)
    executable = source / python_path(target)
    if not executable.is_file():
        raise FileNotFoundError(executable)
    if pathlib.Path(destination).exists():
        shutil.rmtree(destination)
    shutil.copytree(source, destination, symlinks=True)


def host_target() -> targets.Target:
    return targets.for_platform(platform.system(), platform.machine())


def main() -> None:
    parser = argparse.ArgumentParser(description="Fetch the pinned Python runtime")
    parser.add_argument("--target", help="Rust target triple, defaults to the host")
    parser.add_argument("--out-dir", default="target/runtime")
    parser.add_argument("--base-url", default=BASE_URL)
    parser.add_argument("--force", action="store_true")
    arguments = parser.parse_args()
    target = targets.by_triple(arguments.target) if arguments.target else host_target()
    destination = pathlib.Path(arguments.out_dir)
    if arguments.force or not installed(destination, target):
        install(bundle_for(target), arguments.base_url, destination)
    print(f"runtime {VERSION} at {destination}")


if __name__ == "__main__":
    main()
