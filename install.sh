#!/usr/bin/env sh
# Ferox (Fe2O3) — Universal 1-line installer for macOS (Apple Silicon & Intel) and Linux (x64 & ARM64)
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/FAJRIAG/ferox/master/install.sh | sh
# Optional env overrides:
#   FEROX_VERSION=v0.2.0     (default: latest)
#   FEROX_INSTALL_DIR=/path  (default: /opt/homebrew/bin, /usr/local/bin, or ~/.local/bin)

set -eu

REPO="FAJRIAG/ferox"
VERSION="${FEROX_VERSION:-latest}"

say() {
  printf '%s\n' "$*"
}

err() {
  printf 'ERROR: %s\n' "$*" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || err "Perintah '$1' tidak ditemukan. Install '$1' terlebih dahulu."
}

need_cmd curl
need_cmd tar

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$OS" in
  Darwin)
    case "$ARCH" in
      arm64|aarch64) TARGET="aarch64-apple-darwin" ;;
      x86_64)        TARGET="x86_64-apple-darwin" ;;
      *) err "Arsitektur macOS tidak didukung: $ARCH" ;;
    esac
    ;;
  Linux)
    case "$ARCH" in
      x86_64|amd64)  TARGET="x86_64-unknown-linux-gnu" ;;
      aarch64|arm64) TARGET="aarch64-unknown-linux-gnu" ;;
      *) err "Arsitektur Linux tidak didukung: $ARCH" ;;
    esac
    ;;
  *)
    err "OS tidak didukung oleh install.sh ($OS). Untuk Windows gunakan install.ps1."
    ;;
esac

ARCHIVE="ferox-${TARGET}.tar.gz"
if [ "$VERSION" = "latest" ]; then
  BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
  BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
fi

# Tentukan direktori instalasi tanpa memaksa sudo
if [ -n "${FEROX_INSTALL_DIR:-}" ]; then
  INSTALL_DIR="$FEROX_INSTALL_DIR"
elif [ -d "/opt/homebrew/bin" ] && [ -w "/opt/homebrew/bin" ]; then
  INSTALL_DIR="/opt/homebrew/bin"
elif [ -d "/usr/local/bin" ] && [ -w "/usr/local/bin" ]; then
  INSTALL_DIR="/usr/local/bin"
else
  INSTALL_DIR="${HOME}/.local/bin"
fi

mkdir -p "$INSTALL_DIR"

TMP_DIR="$(mktemp -d 2>/dev/null || mktemp -d -t ferox-install)"
cleanup() { rm -rf "$TMP_DIR"; }
trap cleanup EXIT INT TERM

say "◆ Mengunduh ferox (${TARGET}, ${VERSION})..."
if ! curl -fsSL "${BASE_URL}/${ARCHIVE}" -o "${TMP_DIR}/${ARCHIVE}"; then
  err "Gagal mengunduh ${BASE_URL}/${ARCHIVE}. Pastikan release sudah tersedia atau install via: cargo install --git https://github.com/${REPO} ferox"
fi

# Verifikasi SHA256 bila SHA256SUMS.txt tersedia
if curl -fsSL "${BASE_URL}/SHA256SUMS.txt" -o "${TMP_DIR}/SHA256SUMS.txt" 2>/dev/null; then
  EXPECTED="$(grep " ${ARCHIVE}\$" "${TMP_DIR}/SHA256SUMS.txt" | awk '{print $1}' || true)"
  if [ -n "$EXPECTED" ]; then
    if command -v shasum >/dev/null 2>&1; then
      ACTUAL="$(shasum -a 256 "${TMP_DIR}/${ARCHIVE}" | awk '{print $1}')"
    elif command -v sha256sum >/dev/null 2>&1; then
      ACTUAL="$(sha256sum "${TMP_DIR}/${ARCHIVE}" | awk '{print $1}')"
    else
      ACTUAL=""
    fi
    if [ -n "$ACTUAL" ] && [ "$ACTUAL" != "$EXPECTED" ]; then
      err "Checksum SHA256 tidak cocok! expected=${EXPECTED} actual=${ACTUAL}"
    fi
    [ -n "$ACTUAL" ] && say "✓ Checksum SHA256 terverifikasi"
  fi
fi

tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "$TMP_DIR"
[ -f "${TMP_DIR}/ferox" ] || err "Binary 'ferox' tidak ditemukan di dalam arsip."

mv "${TMP_DIR}/ferox" "${INSTALL_DIR}/ferox"
chmod +x "${INSTALL_DIR}/ferox"
ln -sf "${INSTALL_DIR}/ferox" "${INSTALL_DIR}/ferox-tui"

say ""
say "✓ Terpasang: ${INSTALL_DIR}/ferox ($("${INSTALL_DIR}/ferox" --version))"

case ":${PATH}:" in
  *":${INSTALL_DIR}:"*)
    say "  Jalankan langsung: ferox"
    ;;
  *)
    say ""
    say "Tambahkan ke PATH shell kamu agar bisa ketik 'ferox' dari mana saja:"
    say "  export PATH=\"${INSTALL_DIR}:\$PATH\""
    ;;
esac
