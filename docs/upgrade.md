# How do I upgrade rune?

`rune upgrade` downloads the latest release for the current platform, verifies its SHA256 and replaces the `rune` and `rx` binaries of the install root that holds the running executable.

```bash
rune upgrade
```

A new shell is not needed after the upgrade. The command rewrites the entries in `<root>/bin` in place, so the `PATH` entry already loaded keeps working.

## What does rune upgrade do?

`rune upgrade` reuses the layout written by the installers:

1. resolve the target version;
2. download the platform archive and its `.sha256` file into a temporary directory;
3. stop before writing anything when the SHA256 does not match;
4. extract the archive under `<root>/versions/<version>/`;
5. point `<root>/bin/rune` and `<root>/bin/rx` at that version.

On Linux and macOS the two entries in `<root>/bin` are symbolic links, as `install.sh` writes them. On Windows they are copies, as `install.ps1` writes them, because the platform does not follow a link the same way.

The root comes from the running binary: `<root>/versions/<version>/bin/rune` on Linux and macOS, `<root>/bin/rune.exe` next to a `versions` directory on Windows. `RUNE_INSTALL_DIR` sets the root explicitly.

The command uses `curl`, `tar` and `sha256sum` (or `shasum`) on Linux and macOS, and PowerShell on Windows. It installs no other dependency and needs no network beyond the release download.

## Which version does it install?

The latest published release, read from the GitHub API of `RUNE_REPO`, which defaults to `https://github.com/runes-dev/rune`. Set `RUNE_VERSION` to pin a version:

```bash
RUNE_VERSION=0.2.1 rune upgrade
```

The value accepts the tag with or without the `v` prefix. When the target equals the running version, rune prints `rune 0.2.1 is up to date` and writes nothing.

## What if rune came from a package manager?

`rune upgrade` writes below its install root only. A binary installed by apt, Homebrew, Scoop or winget lives outside that root, so the command refuses it and names the command to run instead:

| Install path | Command |
| --- | --- |
| `/usr/bin/rune` | `sudo apt-get install --only-upgrade rune` |
| `/opt/homebrew/Cellar/...` or `.../homebrew/...` | `brew upgrade rune` |
| `.../scoop/apps/rune/...` | `scoop update rune` |
| `.../WinGet/...` | `winget upgrade Espoir-Loem.rune` |

Any other path prints `rune upgrade: this binary was not installed by the rune installer; rerun the installer to upgrade`. Rerunning the installer is the upgrade path for those builds; see [the install page](install.md).

## Environment variables

| Variable | Meaning |
| --- | --- |
| `RUNE_VERSION` | target version, with or without the `v` prefix |
| `RUNE_INSTALL_DIR` | install root, instead of the one detected from the binary |
| `RUNE_REPO` | release repository, `https://github.com/runes-dev/rune` by default |
| `RUNE_RELEASE_API` | URL of the latest release document, instead of the GitHub API of `RUNE_REPO` |

## What the tests cover

`tests/upgrade_cli.rs` builds local release archives with Python and serves them through `file://` URLs, so the suite needs no network and no published release. It proves that an upgrade creates `<root>/versions/<version>/`, publishes both binaries, reports the installed version, stops on a checksum mismatch, reports a missing download, reads the latest release tag, does nothing when the target equals the running version and refuses an unmanaged binary.

A checksum mismatch leaves no version directory: the archive is verified before the install root is touched.
