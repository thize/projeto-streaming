#!/bin/sh
# Usage: build.sh <output directory>
# A capture source is left out when its library is missing, or when WITHOUT_X11=1,
# WITHOUT_PIPEWIRE=1, WITHOUT_KMS=1 or WITHOUT_AVFILTER=1 (VA-API DMA-BUF import) is set.
set -eu
[ $# -eq 1 ] || { echo "uso: build.sh <pasta de saída>" >&2; exit 64; }
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1"
: "${CC:=cc}" "${PKG_CONFIG:=pkg-config}"

packages="libavcodec libavutil libswscale"
defines=""
# optional <name> <requested off> <pkg-config modules...>
optional() {
    name=$1 off=$2
    shift 2
    if [ "$off" != 1 ] && $PKG_CONFIG --exists "$@"; then
        packages="$packages $*"
    else
        defines="$defines -DWITHOUT_$name"
        echo "aviso: compilando sem $name" >&2
    fi
}
optional X11 "${WITHOUT_X11:-0}" x11 xext xfixes xdamage xrandr xcomposite
optional PIPEWIRE "${WITHOUT_PIPEWIRE:-0}" libpipewire-0.3
optional KMS "${WITHOUT_KMS:-0}" libdrm
optional AVFILTER "${WITHOUT_AVFILTER:-0}" libavfilter

# shellcheck disable=SC2086
flags=$($PKG_CONFIG --cflags $packages)
# shellcheck disable=SC2086
libraries=$($PKG_CONFIG --libs $packages)
# shellcheck disable=SC2086
$CC -std=c17 -O2 -Wall -Wextra -Werror $defines ${CFLAGS:-} $flags \
    "$here/main.c" "$here/x11.c" "$here/pipewire.c" "$here/kms.c" "$here/encode.c" "$here/cursor.c" \
    ${LDFLAGS:-} $libraries -lm -o "$1/stream-capture"
