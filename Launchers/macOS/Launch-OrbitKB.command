#!/usr/bin/env sh
# Double-click in Finder to launch Orbit KB in macOS Terminal!

BIN=""
for candidate in \
  "$HOME/.local/bin/orbit-kb" \
  "$HOME/.cargo/bin/orbit-kb" \
  "/usr/local/bin/orbit-kb" \
  "/opt/homebrew/bin/orbit-kb"
do
  if [ -x "$candidate" ]; then
    BIN="$candidate"
    break
  fi
done

if [ -z "$BIN" ] && command -v orbit-kb >/dev/null 2>&1; then
  BIN="$(command -v orbit-kb)"
fi

if [ -z "$BIN" ]; then
  printf "Orbit KB is not installed yet.\n"
  printf "Run the installer in Install/macOS-Apple-Silicon/ or Install/macOS-Intel/ first.\n"
  read -r _
  exit 1
fi

exec "$BIN" "$@"
