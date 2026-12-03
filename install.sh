#!/usr/bin/env sh
# Orbit KB — Clean one-line installer for macOS & Linux
#
# Public install:
#   curl -fsSL https://raw.githubusercontent.com/Cyclopsticks007/OrbitKB/main/install.sh | sh
#
# Private repo validation (while repo is private):
#   GITHUB_TOKEN=<YOUR_TOKEN> sh install.sh
#
# Custom install directory:
#   ORBIT_INSTALL_DIR="$HOME/.local/bin" sh install.sh

set -eu

REPO="${ORBIT_REPO:-Cyclopsticks007/OrbitKB}"
INSTALL_DIR="${ORBIT_INSTALL_DIR:-$HOME/.local/bin}"
BIN_NAME="orbit-kb"

info() { printf "\033[1;36m◎\033[0m %s\n" "$1"; }
ok()   { printf "\033[1;32m✓\033[0m %s\n" "$1"; }
warn() { printf "\033[1;33m!\033[0m %s\n" "$1"; }
err()  { printf "\033[1;31m✗\033[0m %s\n" "$1" >&2; exit 1; }

detect_target() {
  OS="$(uname -s)"
  ARCH="$(uname -m)"
  case "$OS" in
    Darwin)
      case "$ARCH" in
        arm64|aarch64) echo "aarch64-apple-darwin" ;;
        x86_64)        echo "x86_64-apple-darwin" ;;
        *) err "Unsupported macOS architecture: $ARCH" ;;
      esac
      ;;
    Linux)
      case "$ARCH" in
        x86_64|amd64)  echo "x86_64-unknown-linux-gnu" ;;
        aarch64|arm64) echo "aarch64-unknown-linux-gnu" ;;
        *) err "Unsupported Linux architecture: $ARCH" ;;
      esac
      ;;
    *)
      err "Unsupported OS: $OS (build from source with: cargo install --git https://github.com/$REPO)"
      ;;
  esac
}

verify_sha256() {
  FILE="$1"
  EXPECTED="$2"
  if command -v sha256sum >/dev/null 2>&1; then
    ACTUAL="$(sha256sum "$FILE" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    ACTUAL="$(shasum -a 256 "$FILE" | awk '{print $1}')"
  else
    warn "sha256sum/shasum not found — skipping checksum verification"
    return 0
  fi
  if [ "$ACTUAL" != "$EXPECTED" ]; then
    err "SHA-256 checksum mismatch! Expected $EXPECTED, got $ACTUAL"
  fi
  ok "Verified SHA-256 checksum"
}

TARGET="$(detect_target)"
ASSET="${BIN_NAME}-${TARGET}.tar.gz"
API_URL="https://api.github.com/repos/${REPO}/releases/latest"

info "Installing Orbit KB for ${TARGET}..."

command -v curl >/dev/null 2>&1 || err "curl is required to run install.sh."

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

if [ -n "${GITHUB_TOKEN:-}" ]; then
  RELEASE_JSON="$(curl -fsSL -H "Accept: application/vnd.github+json" -H "Authorization: Bearer ${GITHUB_TOKEN}" "$API_URL" 2>/dev/null || true)"
else
  RELEASE_JSON="$(curl -fsSL -H "Accept: application/vnd.github+json" "$API_URL" 2>/dev/null || true)"
fi

DOWNLOAD_URL="$(printf '%s' "$RELEASE_JSON" | grep -Eo "https://[^\"]+/${ASSET}" | head -n 1 || true)"
CHECKSUM_URL="$(printf '%s' "$RELEASE_JSON" | grep -Eo "https://[^\"]+/checksums\.txt" | head -n 1 || true)"

mkdir -p "$INSTALL_DIR"

if [ -n "$DOWNLOAD_URL" ]; then
  info "Downloading prebuilt binary (${ASSET})..."
  if [ -n "${GITHUB_TOKEN:-}" ]; then
    # For private repos, download via the asset API endpoint using application/octet-stream
    ASSET_API_URL="$(printf '%s' "$RELEASE_JSON" | grep -B 10 "\"name\": \"${ASSET}\"" | grep -Eo "https://api\.github\.com/repos/[^\"]+/releases/assets/[0-9]+" | tail -n 1 || true)"
    CHECKSUM_API_URL="$(printf '%s' "$RELEASE_JSON" | grep -B 10 "\"name\": \"checksums.txt\"" | grep -Eo "https://api\.github\.com/repos/[^\"]+/releases/assets/[0-9]+" | tail -n 1 || true)"
    if [ -n "$ASSET_API_URL" ]; then
      curl -fsSL -H "Accept: application/octet-stream" -H "Authorization: Bearer ${GITHUB_TOKEN}" "$ASSET_API_URL" -o "${TMP_DIR}/${ASSET}"
    else
      curl -fsSL -H "Authorization: Bearer ${GITHUB_TOKEN}" "$DOWNLOAD_URL" -o "${TMP_DIR}/${ASSET}"
    fi
    if [ -n "$CHECKSUM_API_URL" ]; then
      curl -fsSL -H "Accept: application/octet-stream" -H "Authorization: Bearer ${GITHUB_TOKEN}" "$CHECKSUM_API_URL" -o "${TMP_DIR}/checksums.txt" || true
    fi
  else
    curl -fsSL "$DOWNLOAD_URL" -o "${TMP_DIR}/${ASSET}"
    if [ -n "$CHECKSUM_URL" ]; then
      curl -fsSL "$CHECKSUM_URL" -o "${TMP_DIR}/checksums.txt" || true
    fi
  fi

  if [ -f "${TMP_DIR}/checksums.txt" ]; then
    EXPECTED="$(grep " ${ASSET}\$" "${TMP_DIR}/checksums.txt" | awk '{print $1}' | head -n 1 || true)"
    if [ -n "$EXPECTED" ]; then
      verify_sha256 "${TMP_DIR}/${ASSET}" "$EXPECTED"
    fi
  fi

  tar -xzf "${TMP_DIR}/${ASSET}" -C "$TMP_DIR"
  BIN_SRC="$(find "$TMP_DIR" -name "$BIN_NAME" -type f | head -n 1)"
  [ -n "$BIN_SRC" ] || err "Archive did not contain ${BIN_NAME}"
  chmod +x "$BIN_SRC"
  mv "$BIN_SRC" "${INSTALL_DIR}/${BIN_NAME}"
  # Clear macOS quarantine attribute if present so the binary launches cleanly
  if [ "$(uname -s)" = "Darwin" ] && command -v xattr >/dev/null 2>&1; then
    xattr -d com.apple.quarantine "${INSTALL_DIR}/${BIN_NAME}" 2>/dev/null || true
  fi
  ok "Installed ${BIN_NAME} to ${INSTALL_DIR}/${BIN_NAME}"

  # Run Orbit KB's built-in launcher installer to create `orbit` alias, wire PATH, and create Orbit KB.app!
  ORBIT_INSTALL_DIR="$INSTALL_DIR" "${INSTALL_DIR}/${BIN_NAME}" install --skip-binary-copy || true
elif command -v cargo >/dev/null 2>&1; then
  warn "No prebuilt release found yet for ${REPO} — building cleanly with Cargo..."
  cargo install --git "https://github.com/${REPO}" --force
  ok "Installed ${BIN_NAME} via Cargo"
  if command -v orbit-kb >/dev/null 2>&1; then
    ORBIT_INSTALL_DIR="$INSTALL_DIR" orbit-kb install || true
  elif [ -x "$HOME/.cargo/bin/orbit-kb" ]; then
    ORBIT_INSTALL_DIR="$INSTALL_DIR" "$HOME/.cargo/bin/orbit-kb" install || true
  fi
else
  err "No prebuilt release found at https://github.com/${REPO}/releases and Cargo is not installed."
fi

case ":${PATH}:" in
  *":${INSTALL_DIR}:"*) ;;
  *)
    warn "${INSTALL_DIR} is not on your PATH yet."
    printf "  Add this to your ~/.zshrc or ~/.bashrc:\n"
    printf "    export PATH=\"%s:\$PATH\"\n\n" "$INSTALL_DIR"
    ;;
esac

printf "\n"
info "Next steps:"
printf "  1. Run \033[1morbit-kb\033[0m to pick your Obsidian vault (or run: orbit-kb \"/path/to/your/vault\")\n"
printf "  2. Update anytime with: \033[1morbit-kb update\033[0m\n"
printf "  3. Optional SSH / Cloudflare Tunnel access is in Tab 6 (off by default).\n"
