import argparse
import pathlib
import shutil

from . import checksums

NAMES = ("install.sh", "install.ps1")


def publish(root: pathlib.Path, out_dir: pathlib.Path) -> list[pathlib.Path]:
    destination = pathlib.Path(out_dir)
    destination.mkdir(parents=True, exist_ok=True)
    written: list[pathlib.Path] = []
    for name in NAMES:
        source = pathlib.Path(root) / "scripts" / name
        published = destination / name
        shutil.copy2(source, published)
        written.extend([published, write_checksum(published, name)])
    return written


def write_checksum(published: pathlib.Path, name: str) -> pathlib.Path:
    value = checksums.line(checksums.digest(published.read_bytes()), name)
    path = published.with_name(f"{name}.sha256")
    path.write_text(value + "\n", encoding="utf-8")
    return path


def main() -> None:
    parser = argparse.ArgumentParser(description="Publish installers and their checksums")
    parser.add_argument("--out-dir", required=True)
    arguments = parser.parse_args()
    root = pathlib.Path(__file__).resolve().parents[2]
    for path in publish(root, arguments.out_dir):
        print(path.name)


if __name__ == "__main__":
    main()
