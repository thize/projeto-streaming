#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Linux ]] || { echo 'Compile no Linux'; exit 1; }
for binary in cargo ffmpeg ffplay secret-tool appimagetool; do
  command -v "$binary" >/dev/null || { echo "Ausente $binary"; exit 1; }
done
cargo test --locked --workspace
cargo build --locked --release -p stream --features ui
app="$(mktemp -d "$PWD/target/Stream.XXXXXX")"
trap 'rm -rf "$app"' EXIT
mkdir -p "$app/usr/bin" dist/local
install -m755 target/release/{stream,launcher} "$app/usr/bin"
for binary in "$app/usr/bin/"*; do
  if ldd "$binary" | grep 'not found'; then exit 1; fi
done
if pkg-config --exists 'sdl3 >= 3.2' 'libavcodec >= 59.37' libavformat libswscale 'libswresample >= 4.7' 'libavutil >= 57.28'; then
  mkdir -p "$app/usr/libexec/stream-vulkan"
  cc -std=c17 -O2 -Wall -Wextra linux/vulkan-player.c \
    $(pkg-config --cflags --libs sdl3 libavformat libavcodec libswscale libswresample libavutil) \
    -o "$app/usr/libexec/stream-vulkan/ffplay"
else
  echo "Sem bibliotecas de desenvolvimento SDL3/FFmpeg. AppImage usará ffplay." >&2
fi
install -m755 linux/AppRun "$app"
cp linux/stream.{desktop,svg} "$app/"
STREAM_SECONDS=3 STREAM_RELIABLE=1 "$app/AppRun" check
ARCH="$(uname -m)" appimagetool "$app" "dist/local/Stream-$(uname -m).AppImage"
