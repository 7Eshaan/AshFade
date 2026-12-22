#!/usr/bin/env sh
# Kakusu installer for macOS (Apple Silicon / Intel) and Linux (x86_64).
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/7Eshaan/Kakusu/main/install.sh | sh
# Optional environment variables:
#   KAKUSU_VERSION      Specific release tag to install (e.g. v0.6.0); defaults to latest
#   KAKUSU_INSTALL_DIR  CLI install directory (default: $HOME/.local/bin)

set -eu

REPO="7Eshaan/Kakusu"
BIN_DIR="${KAKUSU_INSTALL_DIR:-$HOME/.local/bin}"

say() {
    printf 'kakusu: %s\n' "$*"
}

fail() {
    printf 'kakusu error: %s\n' "$*" >&2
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
    if [ -n "${KAKUSU_VERSION:-}" ]; then
        echo "$KAKUSU_VERSION"
        return
    fi

    # Resolve latest tag via GitHub Releases HTTP redirect (no jq or GitHub API rate limits).
    latest_url="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest")"
    tag="${latest_url##*/}"
    if [ -z "$tag" ] || [ "$tag" = "latest" ] || [ "$tag" = "releases" ]; then
        fail "could not determine latest Kakusu release tag; set KAKUSU_VERSION=v0.6.0 and retry"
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
        ''|*[!a-zA-Z0-9._+-]*) fail "invalid Kakusu release tag" ;;
    esac
    archive="kakusu-${version}-${target}.tar.gz"
    base_url="https://github.com/${REPO}/releases/download/${version}"

    tmpdir="$(mktemp -d)"
    trap 'rm -rf "$tmpdir"' EXIT

    say "downloading Kakusu ${version} (${target}) ..."
    curl -fsSL "${base_url}/${archive}" -o "${tmpdir}/${archive}" \
        || fail "failed to download ${base_url}/${archive}"
    curl -fsSL "${base_url}/SHA256SUMS.txt" -o "${tmpdir}/SHA256SUMS.txt" \
        || fail "failed to download SHA256SUMS.txt"

    expected="$(awk -v file="$archive" '$2 == file || $2 == ("*" file) { print $1; exit }' "${tmpdir}/SHA256SUMS.txt")"
    [ -n "$expected" ] || fail "checksum entry for ${archive} not found in SHA256SUMS.txt"

    actual="$(compute_sha256 "${tmpdir}/${archive}")"
    if [ "$actual" != "$expected" ]; then
        printf 'kakusu error: SHA-256 verification failed!\n  expected: %s\n  actual:   %s\n' "$expected" "$actual" >&2
        exit 1
    fi
    say "verified SHA-256 (${actual%????????????????????????????????????????????????????}...)"

    tar -xzf "${tmpdir}/${archive}" -C "$tmpdir"
    stage="${tmpdir}/kakusu-${version}-${target}"
    [ -d "$stage" ] || fail "unexpected archive layout (missing ${stage})"

    mkdir -p "$BIN_DIR"
    cp "${stage}/kakusu" "${BIN_DIR}/kakusu"
    chmod +x "${BIN_DIR}/kakusu"

    os="$(uname -s)"
    if [ "$os" = "Darwin" ]; then
        cp "${stage}/kakusu-app" "${BIN_DIR}/kakusu-app"
        chmod +x "${BIN_DIR}/kakusu-app"

        if [ -d "${stage}/Kakusu.app" ]; then
            if [ -w "/Applications" ]; then
                app_parent="/Applications"
            else
                app_parent="$HOME/Applications"
                mkdir -p "$app_parent"
            fi
            app_dest="${app_parent}/Kakusu.app"
            app_stage="${app_parent}/.Kakusu.app.install.$$"
            rm -rf "$app_stage"
            cp -R "${stage}/Kakusu.app" "$app_stage"
            rm -rf "$app_dest"
            mv "$app_stage" "$app_dest"
            say "installed macOS app -> ${app_dest}"
        fi
    else
        cp "${stage}/kakusu-app" "${BIN_DIR}/kakusu-app"
        chmod +x "${BIN_DIR}/kakusu-app"

        # Install XDG desktop entry for Linux application launchers
        desktop_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
        mkdir -p "$desktop_dir"
        cat > "${desktop_dir}/kakusu.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Kakusu
Comment=100% offline screenshot secret redactor
Exec="${BIN_DIR}/kakusu-app"
Terminal=false
Categories=Utility;Security;Graphics;
EOF
        say "installed desktop entry -> ${desktop_dir}/kakusu.desktop"
    fi

    say "installed CLI -> ${BIN_DIR}/kakusu"

    case ":${PATH}:" in
        *":${BIN_DIR}:"*) ;;
        *)
            say "add ${BIN_DIR} to your PATH:"
            printf '  export PATH="%s:$PATH"\n' "$BIN_DIR"
            ;;
    esac

    if [ "$os" = "Darwin" ] && [ -n "${app_dest:-}" ]; then
        say "launch Kakusu with: open \"${app_dest}\""
    else
        say "launch Kakusu with: kakusu-app  (or CLI: kakusu --help)"
    fi
}

main "$@"
