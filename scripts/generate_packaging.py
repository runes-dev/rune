import argparse
import json
import pathlib

from scripts.release import assets, manifests, targets, version as versions

BASE = pathlib.Path(__file__).resolve().parent


def generate(
    out_dir: pathlib.Path,
    version: str,
    hashes: dict[str, str],
    repository: str,
) -> list[pathlib.Path]:
    destination = pathlib.Path(out_dir)
    windows_asset = assets.name(version, targets.WINDOWS)
    intel_asset = assets.name(version, targets.MACOS_X86)
    arm_asset = assets.name(version, targets.MACOS_ARM)
    windows_url = assets.release_url(repository, version, windows_asset)
    intel_url = assets.release_url(repository, version, intel_asset)
    arm_url = assets.release_url(repository, version, arm_asset)
    written: list[pathlib.Path] = []
    written.extend(write_winget(destination, version, windows_url, hashes[windows_asset]))
    written.append(
        write(
            destination / "scoop" / "rune.json",
            manifests.scoop(version, windows_url, hashes[windows_asset]),
        )
    )
    written.append(
        write(
            destination / "homebrew" / "rune.rb",
            manifests.homebrew(
                version,
                intel_url,
                hashes[intel_asset],
                arm_url,
                hashes[arm_asset],
            ),
        )
    )
    return written


def write_winget(
    destination: pathlib.Path,
    version: str,
    windows_url: str,
    windows_hash: str,
) -> list[pathlib.Path]:
    directory = destination / "winget" / version
    documents = {
        "Espoir-Loem.rune.yaml": manifests.winget_version(version),
        "Espoir-Loem.rune.installer.yaml": manifests.winget_installer(
            version, windows_url, windows_hash
        ),
        "Espoir-Loem.rune.locale.en-US.yaml": manifests.winget_locale(version),
    }
    return [write(directory / name, text) for name, text in documents.items()]


def write(path: pathlib.Path, text: str) -> pathlib.Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


def main() -> None:
    parser = argparse.ArgumentParser(description="Generate package manager manifests")
    parser.add_argument("--out-dir", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--repository", required=True)
    parser.add_argument("--hashes", required=True)
    arguments = parser.parse_args()
    hashes = json.loads(pathlib.Path(arguments.hashes).read_text(encoding="utf-8"))
    written = generate(
        pathlib.Path(arguments.out_dir),
        versions.bare(arguments.version),
        hashes,
        arguments.repository,
    )
    for path in written:
        print(path)


if __name__ == "__main__":
    main()
