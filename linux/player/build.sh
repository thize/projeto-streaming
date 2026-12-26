#!/bin/bash
# Builds stream-player: build.sh <output directory>. Needs the development files of SDL3, FFmpeg,
# libdrm, EGL and GLES2. CC and PKG_CONFIG can point to a cross toolchain.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="${1:?usage: build.sh <output directory>}"
mkdir -p "$out"
pkg="${PKG_CONFIG:-pkg-config}"
libs=(sdl3 libavformat libavcodec libswscale libswresample libavutil)
"$pkg" --exists "${libs[@]}" libdrm egl glesv2 || {
    echo "Faltam pacotes de desenvolvimento: ${libs[*]} libdrm egl glesv2" >&2
    exit 1
}
read -ra cflags <<<"$("$pkg" --cflags "${libs[@]}" libdrm egl glesv2)"
read -ra ldflags <<<"$("$pkg" --libs "${libs[@]}")"
sources=()
for name in main decode render input pads overlay selftest; do
    sources+=("$here/$name.c")
done
# EXTRA_CFLAGS: sanitizers or debug symbols for tests.
read -ra extra <<<"${EXTRA_CFLAGS:-}"
"${CC:-cc}" -std=c17 -D_GNU_SOURCE -O2 -Wall -Wextra -Werror -pthread "${extra[@]}" "${cflags[@]}" \
    "${sources[@]}" "${ldflags[@]}" -o "$out/stream-player"
