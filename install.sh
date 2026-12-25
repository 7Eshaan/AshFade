#!/usr/bin/env sh
# AshFade installer for macOS (Apple Silicon / Intel) and Linux (x86_64).
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/7Eshaan/AshFade/main/install.sh | sh
# Optional environment variables:
#   ASHFADE_VERSION      Specific release tag to install (e.g. v0.8.0); defaults to latest
#   ASHFADE_INSTALL_DIR  CLI install directory (default: $HOME/.local/bin)

set -eu

REPO="7Eshaan/AshFade"
BIN_DIR="${ASHFADE_INSTALL_DIR:-$HOME/.local/bin}"

say() {
    printf 'ashfade: %s\n' "$*"
}

fail() {
    printf 'ashfade error: %s\n' "$*" >&2
    exit 1
}

need_cmd() {
    command -v "$1" >/dev/null 2>&1 || fail "required command not found: $1"
}

detect_target() {
    os="$(uname -s)"
    arch="$(uname -m)"

    case "$os" in
        Darwin)
            case "$arch" in
                arm64|aarch64) echo "aarch64-apple-darwin" ;;
                x86_64|amd64)  echo "x86_64-apple-darwin" ;;
                *) fail "unsupported macOS architecture: $arch" ;;
            esac
            ;;
        Linux)
            case "$arch" in
                x86_64|amd64) echo "x86_64-unknown-linux-gnu" ;;
                *) fail "unsupported Linux architecture: $arch (build from source with cargo)" ;;
            esac
            ;;
        *)
            fail "unsupported OS: $os (for Windows, use install.ps1)"
            ;;
    esac
}

resolve_version() {
    if [ -n "${ASHFADE_VERSION:-}" ]; then
        echo "$ASHFADE_VERSION"
        return
    fi

    # Resolve latest tag via GitHub Releases HTTP redirect (no jq or GitHub API rate limits).
    latest_url="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest")"
    tag="${latest_url##*/}"
    if [ -z "$tag" ] || [ "$tag" = "latest" ] || [ "$tag" = "releases" ]; then
        fail "could not determine latest AshFade release tag; set ASHFADE_VERSION=v0.8.0 and retry"
    fi
    echo "$tag"
}

compute_sha256() {
    if command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    elif command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        fail "neither shasum nor sha256sum found to verify release integrity"
    fi
}

main() {
    need_cmd curl
    need_cmd tar

    target="$(detect_target)"
    version="$(resolve_version)"
    case "$version" in
        ''|*[!a-zA-Z0-9._+-]*) fail "invalid AshFade release tag" ;;
    esac
    archive="ashfade-${version}-${target}.tar.gz"
    base_url="https://github.com/${REPO}/releases/download/${version}"

    tmpdir="$(mktemp -d)"
    trap 'rm -rf "$tmpdir"' EXIT

    say "downloading AshFade ${version} (${target}) ..."
    curl -fsSL "${base_url}/${archive}" -o "${tmpdir}/${archive}" \
        || fail "failed to download ${base_url}/${archive}"
    curl -fsSL "${base_url}/SHA256SUMS.txt" -o "${tmpdir}/SHA256SUMS.txt" \
        || fail "failed to download SHA256SUMS.txt"

    expected="$(awk -v file="$archive" '$2 == file || $2 == ("*" file) { print $1; exit }' "${tmpdir}/SHA256SUMS.txt")"
    [ -n "$expected" ] || fail "checksum entry for ${archive} not found in SHA256SUMS.txt"

    actual="$(compute_sha256 "${tmpdir}/${archive}")"
    if [ "$actual" != "$expected" ]; then
        printf 'ashfade error: SHA-256 verification failed!\n  expected: %s\n  actual:   %s\n' "$expected" "$actual" >&2
        exit 1
    fi
    say "verified SHA-256 (${actual%????????????????????????????????????????????????????}...)"

    tar -xzf "${tmpdir}/${archive}" -C "$tmpdir"
    stage="${tmpdir}/ashfade-${version}-${target}"
    [ -d "$stage" ] || fail "unexpected archive layout (missing ${stage})"

    mkdir -p "$BIN_DIR"
    cp "${stage}/ashfade" "${BIN_DIR}/ashfade"
    chmod +x "${BIN_DIR}/ashfade"

    os="$(uname -s)"
    if [ "$os" = "Darwin" ]; then
        cp "${stage}/ashfade-app" "${BIN_DIR}/ashfade-app"
        chmod +x "${BIN_DIR}/ashfade-app"

        if [ -d "${stage}/AshFade.app" ]; then
            if [ -w "/Applications" ]; then
                app_parent="/Applications"
            else
                app_parent="$HOME/Applications"
                mkdir -p "$app_parent"
            fi
            app_dest="${app_parent}/AshFade.app"
            app_stage="${app_parent}/.AshFade.app.install.$$"
            rm -rf "$app_stage"
            cp -R "${stage}/AshFade.app" "$app_stage"
            rm -rf "$app_dest"
            mv "$app_stage" "$app_dest"
            say "installed macOS app -> ${app_dest}"
        fi
    else
        cp "${stage}/ashfade-app" "${BIN_DIR}/ashfade-app"
        chmod +x "${BIN_DIR}/ashfade-app"

        # Install XDG desktop entry for Linux application launchers
        desktop_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
        mkdir -p "$desktop_dir"
        cat > "${desktop_dir}/ashfade.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=AshFade
Comment=100% offline screenshot secret redactor
Exec="${BIN_DIR}/ashfade-app"
Terminal=false
Categories=Utility;Security;Graphics;
EOF
        say "installed desktop entry -> ${desktop_dir}/ashfade.desktop"
    fi

    say "installed CLI -> ${BIN_DIR}/ashfade"

    case ":${PATH}:" in
        *":${BIN_DIR}:"*) ;;
        *)
            say "add ${BIN_DIR} to your PATH:"
            printf '  export PATH="%s:$PATH"\n' "$BIN_DIR"
            ;;
    esac

    if [ "$os" = "Darwin" ] && [ -n "${app_dest:-}" ]; then
        say "launch AshFade with: open \"${app_dest}\""
    else
        say "launch AshFade with: ashfade-app  (or CLI: ashfade --help)"
    fi
}

main "$@"
