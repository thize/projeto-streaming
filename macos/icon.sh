#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
dir=target/Stream.iconset
mkdir -p "$dir" target/Stream.app/Contents/Resources
for size in 16 32 128 256 512; do
  for scale in 1 2; do
    suffix=""
    if [ "$scale" = 2 ]; then suffix="@2x"; fi
    n=$((size * scale))
    sips -z "$n" "$n" -s format png desktop/assets/stream.png --out "$dir/icon_${size}x${size}${suffix}.png" >/dev/null
  done
done
iconutil -c icns "$dir" -o target/Stream.app/Contents/Resources/Stream.icns
