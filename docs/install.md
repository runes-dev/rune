# How do I install rune?

Install rune by downloading a published release archive, verifying its SHA256, and extracting it into a user owned directory. A release publishes archives for Linux x86_64, macOS x86_64, macOS arm64 and Windows x86_64, each with a `.sha256` file.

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
- `$HOME/.rune/bin/rune` points to the current version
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

The Windows installer uses `%LOCALAPPDATA%\Programs\rune` by default. It copies `rune.exe` into `rune\bin` and prints the directory to add to `PATH`.

## Winget, Scoop and Homebrew

The release workflow generates package manager manifests into `dist/packaging`:

- `winget/<version>/` contains a multi file manifest with identifier `Espoir-Loem.rune`
- `scoop/rune.json` contains the Windows archive URL and hash
- `homebrew/rune.rb` contains the macOS arm64 archive URL and hash

These files are generated from the published checksums, not written by hand. Winget requires the manifest to be submitted to `microsoft/winget-pkgs`; the generated files are the source for that submission. `winget install Espoir-Loem.rune` works only after that submission is merged.

Scoop and Homebrew users can point their package definitions at the generated files once the release is published.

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
```

`package.py` accepts a tag or a bare version and writes the archive plus its `.sha256` file into `dist`.
