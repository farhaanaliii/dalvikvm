#!/bin/sh
# dalvikvm installer. Version-agnostic: latest.json names the release.
# Direct release downloads only; never the GitHub API, never a source build.
set -eu

MANIFEST_URL="${DALVIKVM_MANIFEST_URL:-https://farhaanaliii.github.io/dalvikvm/latest.json}"
BASE_URL="${DALVIKVM_BASE_URL:-https://github.com/farhaanaliii/dalvikvm/releases/download}"
INSTALL_DIR="${DALVIKVM_INSTALL_DIR:-}"

fail() { printf 'dalvikvm installer: %s\n' "$*" >&2; exit 1; }

download() {
    if command -v curl >/dev/null 2>&1; then
        curl -LsSf "$1" -o "$2" || fail "download failed: $1"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$2" "$1" || fail "download failed: $1"
    else
        fail "need curl or wget"
    fi
}

case "$(uname -s)" in
    Linux) os=linux ;;
    Darwin) fail "no macOS release asset; build from source" ;;
    *) fail "unsupported OS: $(uname -s); use install.ps1 on Windows" ;;
esac

case "$(uname -m)" in
    x86_64|amd64) arch=x64 ;;
    aarch64|arm64) arch=arm64 ;;
    *) fail "unsupported CPU: $(uname -m)" ;;
esac
platform="$os-$arch"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

if [ -n "${DALVIKVM_VERSION:-}" ]; then
    version="${DALVIKVM_VERSION#v}"
    asset="dalvikvm-v$version-$platform.tar.gz"
    url="$BASE_URL/v$version/$asset"
    download "$url.sha256" "$tmp/asset.sha256"
    sha="$(awk '{print $1}' "$tmp/asset.sha256")"
else
    # Cache-bust inside the script; the user command stays clean.
    sep='?'; case "$MANIFEST_URL" in *\?*) sep='&' ;; esac
    download "$MANIFEST_URL${sep}t=$(date +%s)" "$tmp/latest.json"
    version="$(sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$tmp/latest.json" | head -1)"
    line="$(grep "\"$platform\"" "$tmp/latest.json" | head -1)"
    url="$(printf '%s' "$line" | sed -n 's/.*"url"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')"
    sha="$(printf '%s' "$line" | sed -n 's/.*"sha256"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')"
    asset="${url##*/}"
fi

[ -n "$version" ] || fail "manifest has no version"
[ -n "$url" ] || fail "no $platform asset in manifest"
case "$url" in *api.github.com*) fail "manifest must use direct release URLs" ;; esac
printf '%s' "$sha" | grep -Eq '^[0-9a-fA-F]{64}$' || fail "manifest has no valid SHA256 for $platform"

printf 'Downloading dalvikvm %s (%s)\n' "$version" "$platform"
download "$url" "$tmp/$asset"

if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$tmp/$asset" | awk '{print $1}')"
elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "$tmp/$asset" | awk '{print $1}')"
else
    fail "need sha256sum or shasum to verify the download"
fi
[ "$(printf '%s' "$actual" | tr 'A-F' 'a-f')" = "$(printf '%s' "$sha" | tr 'A-F' 'a-f')" ] \
    || fail "SHA256 mismatch for $asset; not installing"

mkdir "$tmp/extract"
tar -xzf "$tmp/$asset" -C "$tmp/extract" || fail "could not extract $asset"
binary="$(find "$tmp/extract" -type f -name dalvikvm | head -1)"
[ -n "$binary" ] || fail "archive contains no dalvikvm binary"

if [ -z "$INSTALL_DIR" ]; then
    if [ -n "${PREFIX:-}" ] && [ -d "$PREFIX/bin" ]; then
        INSTALL_DIR="$PREFIX/bin"
    else
        INSTALL_DIR="$HOME/.local/bin"
    fi
fi
mkdir -p "$INSTALL_DIR"
cp "$binary" "$INSTALL_DIR/dalvikvm"
chmod +x "$INSTALL_DIR/dalvikvm"

case ":$PATH:" in
    *":$INSTALL_DIR:"*) ;;
    *)
        rc=""
        case "${SHELL:-}" in
            */zsh) rc="$HOME/.zshrc" ;;
            */bash) rc="$HOME/.bashrc" ;;
            */fish) rc="$HOME/.config/fish/config.fish" ;;
        esac
        if [ -n "$rc" ]; then
            mkdir -p "$(dirname "$rc")"
            if [ "${SHELL##*/}" = fish ]; then
                line="fish_add_path $INSTALL_DIR"
            else
                line="export PATH=\"$INSTALL_DIR:\$PATH\""
            fi
            grep -Fq "$INSTALL_DIR" "$rc" 2>/dev/null || printf '\n%s\n' "$line" >> "$rc"
            printf 'Added %s to PATH in %s; restart your shell.\n' "$INSTALL_DIR" "$rc"
        else
            printf 'Add %s to your PATH.\n' "$INSTALL_DIR"
        fi
        ;;
esac

"$INSTALL_DIR/dalvikvm" -version
printf 'Installed dalvikvm %s to %s/dalvikvm\n' "$version" "$INSTALL_DIR"
