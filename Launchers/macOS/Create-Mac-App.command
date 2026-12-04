#!/usr/bin/env sh
# Double-click to create or refresh ~/Applications/Orbit KB.app (Spotlight & Dock launcher)

set -eu

BIN="$HOME/.local/bin/orbit-kb"
[ -x "$BIN" ] || BIN="$HOME/.cargo/bin/orbit-kb"
[ -x "$BIN" ] || BIN="$(command -v orbit-kb 2>/dev/null || true)"

if [ -z "$BIN" ] || [ ! -x "$BIN" ]; then
  printf "Orbit KB binary not found yet. Run the macOS installer in Install/ first.\n"
  read -r _
  exit 1
fi

"$BIN" install
printf "\nPress Enter to close..."
read -r _
