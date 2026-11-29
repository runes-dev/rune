#!/bin/sh
# Install rune from a published release. Verify the SHA256 before extracting.
set -eu

version=${RUNE_VERSION:-0.1.0}
repository=${RUNE_REPO:-https://github.com/runes-dev/rune}
install_root=${RUNE_INSTALL_DIR:-$HOME/.rune}

case "$(uname -s)" in
    Linux*) operating_system=linux ;;
    Darwin*) operating_system=macos ;;
    *)
        echo "rune: unsupported system: $(uname -s)"
        exit 1
        ;;
esac

case "$(uname -m)" in
    x86_64|amd64) architecture=x86_64 ;;
    arm64|aarch64) architecture=arm64 ;;
    *)
        echo "rune: unsupported architecture: $(uname -m)"
        exit 1
        ;;
esac

asset="rune-${version}-${operating_system}-${architecture}.tar.gz"
base="${repository%/}/releases/download/v${version}"
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' 0 1 2 3 15

curl -fsSL "$base/$asset" -o "$temporary/$asset"
curl -fsSL "$base/$asset.sha256" -o "$temporary/$asset.sha256"

if command -v sha256sum >/dev/null 2>&1; then
    (cd "$temporary" && sha256sum -c "$asset.sha256")
elif command -v shasum >/dev/null 2>&1; then
    (cd "$temporary" && shasum -a 256 -c "$asset.sha256")
else
    echo "rune: no SHA256 tool found"
    exit 1
fi

version_dir="$install_root/versions/$version"
bin_dir="$install_root/bin"
mkdir -p "$version_dir" "$bin_dir"
tar -xzf "$temporary/$asset" -C "$version_dir" --strip-components=1
ln -sf "$version_dir/bin/rune" "$bin_dir/rune"
ln -sf "$version_dir/bin/rx" "$bin_dir/rx"

echo "rune $version installed to $bin_dir/rune"
echo "rx $version installed to $bin_dir/rx"
echo "Add $bin_dir to PATH"
