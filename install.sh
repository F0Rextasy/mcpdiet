#!/bin/sh
# POSIX installer for mcpdiet with strict SHA256 verification against GitHub Releases.
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/F0Rextasy/mcpdiet/main/install.sh | sh
#   MCPDIET_VERSION=v0.3.0 MCPDIET_INSTALL_DIR=/usr/local/bin sh install.sh

set -eu

REPO="F0Rextasy/mcpdiet"
VERSION="${MCPDIET_VERSION:-v0.3.0}"
INSTALL_DIR="${MCPDIET_INSTALL_DIR:-$HOME/.local/bin}"

need_cmd() {
    if ! command -v "$1" >/dev/null 2>&1; then
        echo "error: required command '$1' not found in PATH" >&2
        exit 1
    fi
}

need_cmd curl
need_cmd tar
need_cmd mktemp

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
    Linux)
        case "$ARCH" in
            x86_64|amd64)
                TARGET="x86_64-unknown-linux-musl"
                ;;
            *)
                echo "error: unsupported Linux architecture '$ARCH' (install via: cargo install mcpdiet)" >&2
                exit 1
                ;;
        esac
        ;;
    Darwin)
        case "$ARCH" in
            arm64|aarch64)
                TARGET="aarch64-apple-darwin"
                ;;
            x86_64|amd64)
                TARGET="x86_64-apple-darwin"
                ;;
            *)
                echo "error: unsupported macOS architecture '$ARCH'" >&2
                exit 1
                ;;
        esac
        ;;
    *)
        echo "error: unsupported OS '$OS'. On Windows use Scoop, cargo-binstall, or GitHub Releases zip." >&2
        exit 1
        ;;
esac

ARCHIVE="mcpdiet-${VERSION}-${TARGET}.tar.gz"
BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
ARCHIVE_URL="${BASE_URL}/${ARCHIVE}"
SUMS_URL="${BASE_URL}/SHA256SUMS.txt"

TMPDIR_PATH="$(mktemp -d)"
cleanup() {
    rm -rf "$TMPDIR_PATH"
}
trap cleanup EXIT INT TERM

echo "Downloading ${ARCHIVE}..."
curl -fsSL --proto '=https' --tlsv1.2 "$ARCHIVE_URL" -o "${TMPDIR_PATH}/${ARCHIVE}"
curl -fsSL --proto '=https' --tlsv1.2 "$SUMS_URL" -o "${TMPDIR_PATH}/SHA256SUMS.txt"

EXPECTED_SHA="$(awk -v file="$ARCHIVE" '$2 == file || $2 == "*" file { print $1; exit }' "${TMPDIR_PATH}/SHA256SUMS.txt")"
if [ -z "$EXPECTED_SHA" ]; then
    echo "error: ${ARCHIVE} not listed in SHA256SUMS.txt" >&2
    exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
    ACTUAL_SHA="$(sha256sum "${TMPDIR_PATH}/${ARCHIVE}" | awk '{ print $1 }')"
elif command -v shasum >/dev/null 2>&1; then
    ACTUAL_SHA="$(shasum -a 256 "${TMPDIR_PATH}/${ARCHIVE}" | awk '{ print $1 }')"
else
    echo "error: neither sha256sum nor shasum found; refusing to install unverified binary" >&2
    exit 1
fi

if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
    echo "error: SHA256 mismatch for ${ARCHIVE}" >&2
    echo "  expected: ${EXPECTED_SHA}" >&2
    echo "  actual  : ${ACTUAL_SHA}" >&2
    exit 1
fi

echo "Verified SHA256 (${ACTUAL_SHA})."

mkdir -p "$INSTALL_DIR"
tar -xzf "${TMPDIR_PATH}/${ARCHIVE}" -C "$TMPDIR_PATH"
install -m 0755 "${TMPDIR_PATH}/mcpdiet" "${INSTALL_DIR}/mcpdiet"

echo "Installed mcpdiet ${VERSION} to ${INSTALL_DIR}/mcpdiet"
case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *)
        echo "Note: add ${INSTALL_DIR} to your PATH to run 'mcpdiet' directly."
        ;;
esac
