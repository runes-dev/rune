import argparse
import json
import pathlib

from . import checksums


def load(directory: pathlib.Path) -> dict[str, str]:
    result: dict[str, str] = {}
    for path in sorted(pathlib.Path(directory).glob("*.sha256")):
        result.update(checksums.parse(path.read_text(encoding="utf-8")))
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description="Collect checksum files into one JSON map")
    parser.add_argument("--dist", required=True)
    parser.add_argument("--out", required=True)
    arguments = parser.parse_args()
    path = pathlib.Path(arguments.out)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(load(arguments.dist), indent=2) + "\n", encoding="utf-8")
    print(path)


if __name__ == "__main__":
    main()
