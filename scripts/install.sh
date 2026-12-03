#!/bin/sh
# Install rune from a published release. Verify the SHA256 before extracting.
set -eu

version=${RUNE_VERSION:-0.3.0}
repository=${RUNE_REPO:-https://github.com/runes-dev/rune}
install_root=${RUNE_INSTALL_DIR:-$HOME/.rune}

info() { printf '%s\n' "$1"; }
err() { printf 'rune: %s\n' "$1" >&2; }

case "$(uname -s)" in
    Linux*) operating_system=linux ;;
    Darwin*) operating_system=macos ;;
    *)
        err "unsupported system: $(uname -s)"
        exit 1
        ;;
esac

case "$(uname -m)" in
    x86_64|amd64) architecture=x86_64 ;;
    arm64|aarch64) architecture=arm64 ;;
    *)
        err "unsupported architecture: $(uname -m)"
        exit 1
        ;;
esac

asset="rune-${version}-${operating_system}-${architecture}.tar.gz"
base="${repository%/}/releases/download/v${version}"
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' 0 1 2 3 15

download() {
    url="$1"
    output="$2"
    if [ -t 2 ]; then
        curl -fL --progress-bar -o "$output" "$url"
    else
        curl -fsSL -o "$output" "$url"
    fi
}

info "Downloading rune ${version} (${operating_system}-${architecture})..."
download "$base/$asset" "$temporary/$asset"
download "$base/$asset.sha256" "$temporary/$asset.sha256"

info "Verifying checksum..."
if command -v sha256sum >/dev/null 2>&1; then
    (cd "$temporary" && sha256sum -c "$asset.sha256" >/dev/null)
elif command -v shasum >/dev/null 2>&1; then
    (cd "$temporary" && shasum -a 256 -c "$asset.sha256" >/dev/null)
else
    err "no SHA256 tool found"
    exit 1
fi

version_dir="$install_root/versions/$version"
bin_dir="$install_root/bin"
mkdir -p "$version_dir" "$bin_dir"
tar -xzf "$temporary/$asset" -C "$version_dir" --strip-components=1
ln -sf "$version_dir/bin/rune" "$bin_dir/rune"
ln -sf "$version_dir/bin/rx" "$bin_dir/rx"

env_file="$install_root/env"
printf 'export PATH="%s:$PATH"\n' "$bin_dir" > "$env_file"

profile_line="export PATH=\"$bin_dir:\$PATH\""
for profile in "$HOME/.profile" "$HOME/.bashrc" "$HOME/.zshrc"; do
    if [ -f "$profile" ] && grep -Fq "$profile_line" "$profile"; then
        continue
    fi
    printf '\n%s\n' "$profile_line" >> "$profile"
done

info "rune $version installed to $bin_dir/rune"
info "rx $version installed to $bin_dir/rx"
case ":$PATH:" in
    *":$bin_dir:"*)
        info ""
        info "rune is already on PATH in this shell."
        ;;
    *)
        info ""
        info "To activate now, run:"
        info "  source \"$env_file\""
        info ""
        info "New shells will pick it up automatically."
        ;;
esac
