#!/usr/bin/env sh
# Orbit KB — Apple Silicon Mac (M1 / M2 / M3 / M4) Installer
# Double-click this file in Finder OR run:
#   sh Install/macOS-Apple-Silicon/install-orbit-kb.command

set -eu

REPO="${ORBIT_REPO:-Cyclopsticks007/OrbitKB}"
TARGET="aarch64-apple-darwin"
INSTALL_DIR="${ORBIT_INSTALL_DIR:-$HOME/.local/bin}"
BIN_NAME="orbit-kb"
ASSET="${BIN_NAME}-${TARGET}.tar.gz"
API_URL="https://api.github.com/repos/${REPO}/releases/latest"

info() { printf "\033[1;36m◎\033[0m %s\n" "$1"; }
ok()   { printf "\033[1;32m✓\033[0m %s\n" "$1"; }
warn() { printf "\033[1;33m!\033[0m %s\n" "$1"; }
err()  { printf "\033[1;31m✗\033[0m %s\n" "$1" >&2; exit 1; }

if [ "$(uname -m)" != "arm64" ] && [ "$(uname -m)" != "aarch64" ]; then
  warn "This Mac reports architecture '$(uname -m)' (expected arm64). For Intel Macs, use Install/macOS-Intel/install-orbit-kb.command."
fi

TOKEN="${GITHUB_TOKEN:-}"
if [ -z "$TOKEN" ] && command -v gh >/dev/null 2>&1; then
  TOKEN="$(gh auth token 2>/dev/null || true)"
fi

info "Installing Orbit KB for Apple Silicon Mac (${TARGET})..."

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

if [ -n "$TOKEN" ]; then
  RELEASE_JSON="$(curl -fsSL -H "Accept: application/vnd.github+json" -H "Authorization: Bearer ${TOKEN}" "$API_URL" 2>/dev/null || true)"
else
  RELEASE_JSON="$(curl -fsSL -H "Accept: application/vnd.github+json" "$API_URL" 2>/dev/null || true)"
fi

DOWNLOAD_URL="$(printf '%s' "$RELEASE_JSON" | grep -Eo "https://[^\"]+/${ASSET}" | head -n 1 || true)"
CHECKSUM_URL="$(printf '%s' "$RELEASE_JSON" | grep -Eo "https://[^\"]+/checksums\.txt" | head -n 1 || true)"

mkdir -p "$INSTALL_DIR"

if [ -n "$DOWNLOAD_URL" ]; then
  info "Downloading ${ASSET}..."
  if [ -n "$TOKEN" ]; then
    ASSET_API="$(printf '%s' "$RELEASE_JSON" | grep -B 10 "\"name\": \"${ASSET}\"" | grep -Eo "https://api\.github\.com/repos/[^\"]+/releases/assets/[0-9]+" | tail -n 1 || true)"
    SUM_API="$(printf '%s' "$RELEASE_JSON" | grep -B 10 "\"name\": \"checksums.txt\"" | grep -Eo "https://api\.github\.com/repos/[^\"]+/releases/assets/[0-9]+" | tail -n 1 || true)"
    if [ -n "$ASSET_API" ]; then
      curl -fsSL -H "Accept: application/octet-stream" -H "Authorization: Bearer ${TOKEN}" "$ASSET_API" -o "${TMP_DIR}/${ASSET}"
    else
      curl -fsSL -H "Authorization: Bearer ${TOKEN}" "$DOWNLOAD_URL" -o "${TMP_DIR}/${ASSET}"
    fi
    if [ -n "$SUM_API" ]; then
      curl -fsSL -H "Accept: application/octet-stream" -H "Authorization: Bearer ${TOKEN}" "$SUM_API" -o "${TMP_DIR}/checksums.txt" || true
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
      ACTUAL="$(shasum -a 256 "${TMP_DIR}/${ASSET}" | awk '{print $1}')"
      [ "$ACTUAL" = "$EXPECTED" ] || err "SHA-256 mismatch! Expected $EXPECTED, got $ACTUAL"
      ok "Verified SHA-256 checksum"
    fi
  fi

  tar -xzf "${TMP_DIR}/${ASSET}" -C "$TMP_DIR"
  BIN_SRC="$(find "$TMP_DIR" -name "$BIN_NAME" -type f | head -n 1)"
  [ -n "$BIN_SRC" ] || err "Archive did not contain ${BIN_NAME}"
  chmod +x "$BIN_SRC"
  mv "$BIN_SRC" "${INSTALL_DIR}/${BIN_NAME}"
  xattr -d com.apple.quarantine "${INSTALL_DIR}/${BIN_NAME}" 2>/dev/null || true
  ORBIT_INSTALL_DIR="$INSTALL_DIR" "${INSTALL_DIR}/${BIN_NAME}" install --skip-binary-copy
else
  err "Could not fetch release from https://github.com/${REPO}/releases. (If repo is private, export GITHUB_TOKEN or run 'gh auth login'.)"
fi

printf "\n"
ok "Done! Open 'Orbit KB' from Spotlight (Cmd+Space) or type 'orbit' in a new Terminal."
