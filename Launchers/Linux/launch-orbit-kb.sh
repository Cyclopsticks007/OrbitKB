#!/usr/bin/env sh
# Linux launcher for Orbit KB — opens inside your preferred terminal emulator

BIN="$HOME/.local/bin/orbit-kb"
[ -x "$BIN" ] || BIN="$HOME/.cargo/bin/orbit-kb"
[ -x "$BIN" ] || BIN="$(command -v orbit-kb 2>/dev/null || true)"

if [ -z "$BIN" ] || [ ! -x "$BIN" ]; then
  printf "Orbit KB is not installed yet. Run: sh Install/Linux/install-orbit-kb.sh\n" >&2
  exit 1
fi

# If already running inside an interactive terminal, exec directly
if [ -t 0 ] && [ -t 1 ]; then
  exec "$BIN" "$@"
fi

# Otherwise spawn in the first available Linux terminal emulator
if command -v ghostty >/dev/null 2>&1; then
  exec ghostty -e "$BIN" "$@"
elif command -v kitty >/dev/null 2>&1; then
  exec kitty "$BIN" "$@"
elif command -v alacritty >/dev/null 2>&1; then
  exec alacritty -e "$BIN" "$@"
elif command -v wezterm >/dev/null 2>&1; then
  exec wezterm start -- "$BIN" "$@"
elif command -v gnome-terminal >/dev/null 2>&1; then
  exec gnome-terminal -- "$BIN" "$@"
elif command -v konsole >/dev/null 2>&1; then
  exec konsole -e "$BIN" "$@"
elif command -v xfce4-terminal >/dev/null 2>&1; then
  exec xfce4-terminal -x "$BIN" "$@"
elif command -v x-terminal-emulator >/dev/null 2>&1; then
  exec x-terminal-emulator -e "$BIN" "$@"
else
  exec xterm -e "$BIN" "$@"
fi
