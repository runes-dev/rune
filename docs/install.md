# How do I install rune?

Install rune by downloading a published release archive, verifying its SHA256, and extracting it into a user owned directory. A release publishes archives for Linux x86_64, macOS x86_64, macOS arm64 and Windows x86_64, each with a `.sha256` file. Every archive contains both executables, `rune` and `rx`, with `.exe` on Windows.

A release does not install clang for you. rune compiles generated LLVM IR with `clang -O2` at compile time, so `clang` must be on `PATH`. Check it before installing:

```bash
clang --version
```

## Linux and macOS with curl

Download the installer and its checksum from the same release, then verify before running:

```bash
curl -fsSL -o install.sh https://github.com/runes-dev/rune/releases/latest/download/install.sh
curl -fsSL -o install.sh.sha256 https://github.com/runes-dev/rune/releases/latest/download/install.sh.sha256
sha256sum -c install.sh.sha256
sh install.sh
```

On macOS, use `shasum -a 256 -c install.sh.sha256` if `sha256sum` is not available.

The script installs into `$HOME/.rune` by default:

- `$HOME/.rune/versions/<version>/` holds one version
- `$HOME/.rune/bin/rune` and `$HOME/.rune/bin/rx` point to the current version
- add `$HOME/.rune/bin` to `PATH`

To pin a version and a different root:

```bash
RUNE_VERSION=0.1.0 RUNE_INSTALL_DIR="$HOME/tools/rune" sh install.sh
```

The script never uses `curl | sh`. It verifies the checksum of every downloaded artifact before extraction.

## Windows with PowerShell

```powershell
$base = "https://github.com/runes-dev/rune/releases/latest/download"
Invoke-WebRequest -Uri "$base/install.ps1" -OutFile install.ps1
Invoke-WebRequest -Uri "$base/install.ps1.sha256" -OutFile install.ps1.sha256
$expected = (Get-Content install.ps1.sha256).Split("  ")[0]
$actual = (Get-FileHash -Algorithm SHA256 install.ps1).Hash.ToLowerInvariant()
if ($expected.ToLowerInvariant() -ne $actual) { throw "checksum mismatch" }
.\install.ps1
```

The Windows installer uses `%LOCALAPPDATA%\Programs\rune` by default. It copies `rune.exe` and `rx.exe` into `rune\bin` and prints the directory to add to `PATH`.

## Linux with apt

Each release publishes a Debian package for Linux x86_64 with a `.deb.sha256` checksum. On Debian or Ubuntu, install the package directly:

```bash
curl -fsSLO https://github.com/runes-dev/rune/releases/latest/download/rune-0.1.0-linux-x86_64.deb
curl -fsSLO https://github.com/runes-dev/rune/releases/latest/download/rune-0.1.0-linux-x86_64.deb.sha256
sha256sum -c rune-0.1.0-linux-x86_64.deb.sha256
sudo apt-get install -y ./rune-0.1.0-linux-x86_64.deb
```

The package installs `/usr/bin/rune` and `/usr/bin/rx`. The version in the file name is the released version, without the `v` prefix of the tag.

## Winget, Scoop and Homebrew

The release workflow generates package manager manifests into `dist/packaging`:

- `winget/<version>/` contains a multi file manifest with identifier `Espoir-Loem.rune`
- `scoop/rune.json` contains the Windows archive URL and hash
- `homebrew/rune.rb` contains one URL and hash per macOS architecture

Each manifest exposes both `rune` and `rx`. Winget paths use the archive layout `rune\bin\rune.exe` and `rune\bin\rx.exe`. Scoop uses `rune\bin\rune.exe` and `rune\bin\rx.exe`. Homebrew uses `rune/bin/rune` and `rune/bin/rx`.

These files are generated from the published checksums, not written by hand. `python -m scripts.release.validate_manifests --packaging dist/packaging --version 0.1.0` checks their identifiers, hashes, paths and architecture blocks. Winget requires the manifest to be submitted to `microsoft/winget-pkgs`; the generated files are the source for that submission. `winget install Espoir-Loem.rune` works only after that submission is merged.

The `Install checks` workflow runs after each release. It installs with `install.sh` on Linux and macOS, with `apt` on Ubuntu, with `install.ps1` on Windows, and validates the three generated manifests.

## Building from source

```bash
git clone https://github.com/runes-dev/rune.git
cd rune
cargo build --release
./target/release/rune examples/fib.py
```

The build gate is `python3 scripts/verify.py`. It runs formatting, the Rust tests, the release tests, the release build, a character check and an attribution check.

The local release build for one target is:

```bash
python3 -m scripts.release.build --target x86_64-unknown-linux-gnu
python3 -m scripts.release.package --version v0.1.0 --target x86_64-unknown-linux-gnu --out-dir dist
python3 -m scripts.release.debian --version v0.1.0 --dist dist --out-dir dist
```

`package.py` accepts a tag or a bare version and writes the archive plus its `.sha256` file into `dist`. `debian.py` reads that archive and writes the Debian package with its own checksum.
