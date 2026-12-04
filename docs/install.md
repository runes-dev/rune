# How do I install rune?

Install rune with one command. The command downloads the published installer, which verifies the release archive SHA256, extracts it into a user owned directory and adds the binaries to `PATH` for new shells. A release publishes archives for Linux x86_64, macOS x86_64, macOS arm64 and Windows x86_64, each with a `.sha256` file. Every archive contains both executables, `rune` and `rx`, with `.exe` on Windows, and the pinned Python 3.14.10 runtime under `runtime/`.

A release does not install clang for you. rune compiles generated LLVM IR with `clang -O2` at compile time, so `clang` must be on `PATH`. Check it before installing:

```bash
clang --version
```

## Linux and macOS with curl

Run one command:

```bash
curl -fsSL https://runes-dev.github.io/rune/install.sh | sh
```

Open a new terminal before running `rune` or `rx`. The installer changes the files read by new shells, not the environment of the shell that ran it. When the install directory is already on `PATH`, as in a reinstall, the installer says so and prints no activation command.

The installer installs into `$HOME/.rune` by default:

- `$HOME/.rune/versions/<version>/` holds one version
- `$HOME/.rune/bin/rune` and `$HOME/.rune/bin/rx` point to the current version
- `$HOME/.rune/bin` is added to `.profile`, `.bashrc` and `.zshrc` for new shells

To pin a version and a different root, still in one command:

```bash
RUNE_VERSION=0.3.0 RUNE_INSTALL_DIR="$HOME/tools/rune" sh -c "$(curl -fsSL https://runes-dev.github.io/rune/install.sh)"
```

The installer verifies the archive SHA256 before extraction. It does not ask for a separate checksum command.

## Windows with PowerShell

Run one command:

```powershell
irm https://runes-dev.github.io/rune/install.ps1 | iex
```

The Windows installer uses `%LOCALAPPDATA%\Programs\rune` by default. It verifies the archive SHA256, copies `rune.exe` and `rx.exe` into `rune\bin`, and adds that directory to the user `PATH` for new shells.

To pin a version and a different root:

```powershell
$env:RUNE_VERSION="0.3.0"; $env:RUNE_INSTALL_DIR="C:\tools\rune"; irm https://runes-dev.github.io/rune/install.ps1 | iex
```

## Upgrading an existing install

An install created by `install.sh` or `install.ps1` moves to the latest release with:

```bash
rune upgrade
```

The command verifies the SHA256 of the new archive before it replaces anything, installs under `versions/<version>/` and repoints `bin/rune` and `bin/rx`. Set `RUNE_VERSION` to pin a version. A package manager install lives outside that root, so `rune upgrade` refuses it and names the command to run instead. See [the upgrade page](upgrade.md).

## Linux with apt

Each release publishes a Debian package for Linux x86_64 with a `.deb.sha256` checksum. On Debian or Ubuntu, install the package directly:

```bash
curl -fsSLO https://github.com/runes-dev/rune/releases/latest/download/rune-0.3.0-linux-x86_64.deb
curl -fsSLO https://github.com/runes-dev/rune/releases/latest/download/rune-0.3.0-linux-x86_64.deb.sha256
sha256sum -c rune-0.3.0-linux-x86_64.deb.sha256
sudo apt-get install -y ./rune-0.3.0-linux-x86_64.deb
```

The package installs `/usr/bin/rune`, `/usr/bin/rx` and the pinned Python runtime under `/usr/lib/rune/runtime`, so `rune python` needs no host Python. The version in the file name is the released version, without the `v` prefix of the tag.

## Winget, Scoop and Homebrew

The release workflow generates package manager manifests into `dist/packaging`:

- `winget/<version>/` contains a multi file manifest with identifier `Espoir-Loem.rune`
- `scoop/rune.json` contains the Windows archive URL and hash
- `homebrew/rune.rb` contains one URL and hash per macOS architecture

Each manifest exposes both `rune` and `rx`. Winget paths use the archive layout `rune\bin\rune.exe` and `rune\bin\rx.exe`. Scoop uses `bin\rune.exe` and `bin\rx.exe`. Homebrew uses `bin/rune` and `bin/rx`.

These files are generated from the published checksums, not written by hand. `python -m scripts.release.validate_manifests --packaging dist/packaging --version 0.3.0` checks their identifiers, hashes, paths and architecture blocks. Winget requires the manifest to be submitted to `microsoft/winget-pkgs`; the generated files are the source for that submission. `winget install Espoir-Loem.rune` works only after that submission is merged.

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
python3 -m scripts.release.package --version v0.3.0 --target x86_64-unknown-linux-gnu --out-dir dist
python3 -m scripts.release.debian --version v0.3.0 --dist dist --out-dir dist
```

`build.py` fetches the pinned Python runtime for the target, verifies its SHA256, points `PYO3_PYTHON` at it and builds with the `python-bridge` feature. The fetched tree is cached in `target/runtime-cache/<triple>`, so `package.py` stages the same tree under `rune/runtime` without a second download. `package.py` accepts a tag or a bare version and writes the archive plus its `.sha256` file into `dist`. `debian.py` reads the archive and writes the Debian package with its own checksum, with the runtime under `/usr/lib/rune/runtime`.
