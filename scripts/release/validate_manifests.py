import argparse
import json
import pathlib
import re

HASH = re.compile(r"^[0-9a-fA-F]{64}$")
PACKAGE_IDENTIFIER = "PackageIdentifier: Espoir-Loem.rune"


def validate(directory: pathlib.Path, version: str) -> list[str]:
    root = pathlib.Path(directory)
    errors: list[str] = []
    errors.extend(validate_winget(root / "winget" / version, version))
    errors.extend(validate_scoop(root / "scoop" / "rune.json"))
    errors.extend(validate_homebrew(root / "homebrew" / "rune.rb", version))
    return errors


def read(path: pathlib.Path, errors: list[str]) -> str:
    if not path.is_file():
        errors.append(f"missing manifest: {path}")
        return ""
    return path.read_text(encoding="utf-8")


def validate_winget(directory: pathlib.Path, version: str) -> list[str]:
    errors: list[str] = []
    version_text = read(directory / "Espoir-Loem.rune.yaml", errors)
    installer = read(directory / "Espoir-Loem.rune.installer.yaml", errors)
    locale = read(directory / "Espoir-Loem.rune.locale.en-US.yaml", errors)
    for text in (version_text, installer, locale):
        if text and PACKAGE_IDENTIFIER not in text:
            errors.append(f"wrong winget identifier: {directory}")
    if version_text and f"PackageVersion: {version}" not in version_text:
        errors.append("winget version does not match the release")
    if installer:
        for name in ("rune", "rx"):
            if f"RelativeFilePath: rune\\bin\\{name}.exe" not in installer:
                errors.append(f"winget does not expose rune\\bin\\{name}.exe")
        for line in installer.splitlines():
            if "InstallerSha256:" in line and not HASH.fullmatch(line.split(":", 1)[1].strip()):
                errors.append("winget installer hash is not a SHA256 digest")
    if locale and "Publisher: Espoir Loemba" not in locale:
        errors.append("winget locale has no publisher")
    return errors


def validate_scoop(path: pathlib.Path) -> list[str]:
    text = read(path, [])
    if not text:
        return [f"missing manifest: {path}"]
    manifest = json.loads(text)
    errors: list[str] = []
    if manifest.get("extract_dir") != "rune":
        errors.append("scoop does not extract the rune directory")
    expected = ["rune\\bin\\rune.exe", "rune\\bin\\rx.exe"]
    if manifest.get("bin") != expected:
        errors.append("scoop does not expose both executables")
    if not HASH.fullmatch(str(manifest.get("hash", ""))):
        errors.append("scoop hash is not a SHA256 digest")
    return errors


def validate_homebrew(path: pathlib.Path, version: str) -> list[str]:
    text = read(path, [])
    if not text:
        return [f"missing manifest: {path}"]
    errors: list[str] = []
    if f'version "{version}"' not in text:
        errors.append("homebrew version does not match the release")
    if "Hardware::CPU.intel?" not in text:
        errors.append("homebrew does not distinguish both architectures")
    hashes = re.findall(r'sha256 "([0-9a-fA-F]+)"', text)
    if len(hashes) != 2 or any(not HASH.fullmatch(value) for value in hashes):
        errors.append("homebrew must publish one SHA256 digest per architecture")
    for name in ("rune", "rx"):
        if f'bin.install "rune/bin/{name}" => "{name}"' not in text:
            errors.append(f"homebrew does not install {name}")
    return errors


def main() -> None:
    parser = argparse.ArgumentParser(description="Validate generated package manager manifests")
    parser.add_argument("--packaging", required=True)
    parser.add_argument("--version", required=True)
    arguments = parser.parse_args()
    errors = validate(pathlib.Path(arguments.packaging), arguments.version)
    for error in errors:
        print(f"manifest check: {error}")
    if errors:
        raise SystemExit(1)
    print("manifest check: ok")


if __name__ == "__main__":
    main()
