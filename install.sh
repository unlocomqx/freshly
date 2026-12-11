#!/usr/bin/env bash
set -euo pipefail

REPO="unlocomqx/freshly"
URL="${FRESHLY_ZIP_URL:-https://github.com/$REPO/releases/latest/download/Freshly-macos.zip}"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Freshly only runs on macOS." >&2
  exit 1
fi

DEST="/Applications"
if [[ ! -w "$DEST" ]]; then
  DEST="$HOME/Applications"
  mkdir -p "$DEST"
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "Downloading Freshly..."
curl -fsSL "$URL" -o "$TMP/Freshly.zip"
ditto -x -k "$TMP/Freshly.zip" "$TMP"

if pgrep -xq freshly; then
  pkill -x freshly || true
fi
rm -rf "$DEST/Freshly.app"
mv "$TMP/Freshly.app" "$DEST/"
xattr -dr com.apple.quarantine "$DEST/Freshly.app" 2>/dev/null || true

BIN="$DEST/Freshly.app/Contents/MacOS/freshly"
if [[ -f "$HOME/Library/LaunchAgents/com.freshly.sync.plist" ]]; then
  "$BIN" install && echo "Background job updated."
fi

echo "Installed to $DEST/Freshly.app"
echo "CLI: $BIN sync"
open "$DEST/Freshly.app"
