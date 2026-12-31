#!/bin/bash
# Runs the AppImage on distributions that never saw the project, without installing anything first:
# session with the diagnostic scene, the native programs, the menu entry and its removal.
# Then it adds only a virtual screen and opens the launcher.
#   bash linux/test-clean-distros.sh dist/local/Stream-x86_64.AppImage [image...]
set -euo pipefail
image="$(realpath "${1:?use: test-clean-distros.sh ARQUIVO.AppImage [imagem...]}")"
shift
engine="${CONTAINER:-podman}"
# The file name carries the CPU, so an ARM64 package can also be tried under emulation.
case "$image" in *aarch64*) cpu=linux/arm64;; *) cpu=linux/amd64;; esac
distros=("$@")
if [[ ${#distros[@]} -eq 0 ]]; then
  distros=(docker.io/library/debian:13 docker.io/library/ubuntu:24.04 docker.io/library/ubuntu:26.04
    registry.fedoraproject.org/fedora:latest registry.opensuse.org/opensuse/tumbleweed:latest)
  # SteamOS is built from Arch, which publishes only x86_64 images.
  [[ $cpu != linux/amd64 ]] || distros+=(docker.io/library/archlinux:latest)
fi

bare='
set -eu
export HOME=/tmp/home APPIMAGE_EXTRACT_AND_RUN=1
mkdir -p "$HOME"
app=/tmp/Stream.AppImage
STREAM_SECONDS=3 "$app" check
legacy="$HOME/.local/share/icons/hicolor/scalable/apps/local.stream.desktop.svg"
mkdir -p "$(dirname "$legacy")"
touch "$legacy"
"$app" --install
[ ! -e "$legacy" ]
[ -s "$HOME/.local/share/icons/hicolor/512x512/apps/local.stream.desktop.png" ]
grep -q "^Exec=\"/tmp/Stream.AppImage\"$" "$HOME/.local/share/applications/local.stream.desktop.desktop"
"$app" --uninstall
# The session log stays: it belongs to the person, not to the menu entry.
[ -z "$(find "$HOME/.local/share/applications" "$HOME/.local/share/icons" -type f)" ]
cd /tmp && "$app" --appimage-extract >/dev/null
for tool in stream-player stream-capture; do
  extra=$(for d in squashfs-root/usr/lib-fallback/*/; do n=$(basename "$d"); { ldconfig -p || /sbin/ldconfig -p; } 2>/dev/null | grep -q "	$n (" || printf "%s:" "$PWD/$d"; done)
  LD_LIBRARY_PATH="$extra" squashfs-root/usr/bin/native/$tool --self-test
done
'
screen='
set -eu
export HOME=/tmp/home APPIMAGE_EXTRACT_AND_RUN=1 DISPLAY=:77
{ if command -v apt-get; then apt-get update && apt-get install -y --no-install-recommends xvfb x11-utils mesa-vulkan-drivers
  elif command -v dnf; then dnf install -y xorg-x11-server-Xvfb xwininfo mesa-vulkan-drivers
  elif command -v pacman; then pacman -Syu --noconfirm xorg-server-xvfb xorg-xwininfo vulkan-swrast
  else zypper -n install xorg-x11-server-Xvfb xwininfo libvulkan_lvp; fi; } >/tmp/install.log 2>&1 || { tail -5 /tmp/install.log; exit 9; }
Xvfb :77 -screen 0 1280x800x24 >/dev/null 2>&1 &
sleep 2
/tmp/Stream.AppImage >/tmp/launcher.log 2>&1 &
launcher=$!
for _ in $(seq 40); do
  # Some failures only close it after the window is there.
  xwininfo -root -tree | grep -q "\"Stream" && sleep 4 && kill $launcher && { echo launcher=window; exit 0; }
  kill -0 $launcher 2>/dev/null || break
  sleep 0.5
done
tail -20 /tmp/launcher.log
exit 1
'
status=0
for distro in "${distros[@]}"; do
  for phase in bare screen; do
    log="$(mktemp)"
    if "$engine" run --rm --platform "$cpu" -v "$image:/tmp/Stream.AppImage:ro" "$distro" sh -c "${!phase}" >"$log" 2>&1; then
      echo "OK    $distro $phase"
    else
      echo "FALHA $distro $phase"
      tail -15 "$log" | sed 's/^/      /'
      status=1
    fi
    rm -f "$log"
  done
done
exit $status
