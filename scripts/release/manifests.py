import json

VERSION_SCHEMA = "https://aka.ms/winget-manifest.version.1.10.0.schema.json"
INSTALLER_SCHEMA = "https://aka.ms/winget-manifest.installer.1.10.0.schema.json"
LOCALE_SCHEMA = "https://aka.ms/winget-manifest.defaultLocale.1.10.0.schema.json"
REPOSITORY = "https://github.com/runes-dev/rune"


def winget_version(version: str) -> str:
    return f"""# yaml-language-server: $schema={VERSION_SCHEMA}

PackageIdentifier: Espoir-Loem.rune
PackageVersion: {version}
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.10.0
"""


def winget_installer(version: str, url: str, sha256: str) -> str:
    return f"""# yaml-language-server: $schema={INSTALLER_SCHEMA}

PackageIdentifier: Espoir-Loem.rune
PackageVersion: {version}
InstallerLocale: en-US
InstallerType: zip
NestedInstallerType: portable
Scope: user
InstallModes:
- interactive
- silent
UpgradeBehavior: install
Commands:
- rune
Installers:
- Architecture: x64
  InstallerUrl: {url}
  InstallerSha256: {sha256}
  NestedInstallerFiles:
  - RelativeFilePath: bin\\rune.exe
ManifestType: installer
ManifestVersion: 1.10.0
"""


def winget_locale(version: str) -> str:
    return f"""# yaml-language-server: $schema={LOCALE_SCHEMA}

PackageIdentifier: Espoir-Loem.rune
PackageVersion: {version}
PackageLocale: en-US
Publisher: Espoir Loemba
PublisherUrl: https://github.com/Espoir-Loem
PackageName: rune
PackageUrl: {REPOSITORY}
License: MIT
LicenseUrl: {REPOSITORY}/blob/main/LICENSE
ShortDescription: Ahead of time Python compiler and runtime
Description: rune compiles a supported subset of Python to a native binary, caches it, and runs it.
Moniker: rune
Tags:
- compiler
- python
- rust
ManifestType: defaultLocale
ManifestVersion: 1.10.0
"""


def scoop(version: str, url: str, sha256: str) -> str:
    manifest = {
        "version": version,
        "url": url,
        "hash": sha256,
        "extract_dir": "rune",
        "bin": "rune/bin/rune.exe",
    }
    return json.dumps(manifest, indent=2) + "\n"


def homebrew(version: str, url: str, sha256: str) -> str:
    return f"""class Rune < Formula
  desc "Ahead of time Python compiler and runtime"
  homepage "{REPOSITORY}"
  url "{url}"
  sha256 "{sha256}"
  license "MIT"

  def install
    bin.install "rune/bin/rune" => "rune"
  end
end
"""
