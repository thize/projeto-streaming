#!/bin/sh
# Builds Stream.app for this Mac, signs it with the stable local identity
# (Pacebar-compatible, preserving TCC permissions across reinstalls), and
# installs it in /Applications/Stream.app.
#
# Usage: sh macos/install-mac-local.sh [--skip-build] [--no-open]
set -eu

SKIP_BUILD=0
OPEN_AFTER=1
for arg in "$@"; do
  case "$arg" in
    --skip-build) SKIP_BUILD=1 ;;
    --no-open) OPEN_AFTER=0 ;;
    *)
      echo "Uso: $0 [--skip-build] [--no-open]" >&2
      exit 2
      ;;
  esac
done

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/target/Stream.app"
DEST="/Applications/Stream.app"

cd "$ROOT"

if [ "$SKIP_BUILD" -eq 0 ]; then
  SIGN_ID="$(sh macos/ensure-signing-identity.sh)"
  export STREAM_SIGN_IDENTITY="$SIGN_ID"
  cargo build --locked --release --features ui
  sh macos/build.sh
fi

test -d "$APP"
codesign --verify --deep --strict "$APP"

REQ="$(codesign -d -r- "$APP" 2>&1)"
echo "$REQ"
if ! printf '%s\n' "$REQ" | grep -q 'certificate leaf'; then
  echo "error: recusando instalar bundle ad-hoc (sem 'certificate leaf'). Permissões TCC seriam perdidas." >&2
  exit 1
fi

osascript -e 'tell application "Stream" to quit' 2>/dev/null || true
pkill -f '/Applications/Stream.app/Contents/MacOS/StreamClient' 2>/dev/null || true
sleep 1

rm -rf "$DEST"
ditto "$APP" "$DEST"
codesign --verify --deep --strict "$DEST"

echo "Instalado em $DEST com assinatura persistente."
if [ "$OPEN_AFTER" -eq 1 ]; then
  open -a "$DEST"
fi
