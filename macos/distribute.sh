#!/bin/bash
# Assemble local development artifacts without publishing or modifying an installed copy.
set -euo pipefail
cd "$(dirname "$0")/.."
out="$PWD/dist/local/stream-0.2.0"
mkdir -p "$out"
codesign --verify --deep --strict target/Stream.app
ditto -c -k --norsrc --noextattr --noacl --keepParent target/Stream.app "$out/Stream-Mac.zip"
ditto -c -k --norsrc --noextattr --noacl --keepParent target/ios/Build/Products/Debug-iphonesimulator/Stream.app "$out/Stream-Simulator-arm64.zip"
cp mobile/android/app/build/outputs/apk/debug/app-debug.apk "$out/Stream-Android-arm64-debug.apk"
export JAVA_HOME="${JAVA_HOME:-/Applications/Android Studio.app/Contents/jbr/Contents/Home}"
sdk="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
signer="${APKSIGNER:-$sdk/build-tools/36.0.0/apksigner}"
if [[ ! -x "$signer" ]]; then signer="$(command -v apksigner)"; fi
"$signer" verify "$out/Stream-Android-arm64-debug.apk"
extras=()
if [[ -f target/aarch64-unknown-linux-gnu/release/stream ]]; then
  file target/aarch64-unknown-linux-gnu/release/stream | grep -q 'ELF 64-bit.*ARM aarch64'
  tar -czf "$out/Stream-Linux-arm64-cli.tar.gz" -C target/aarch64-unknown-linux-gnu/release stream
  tar -xOzf "$out/Stream-Linux-arm64-cli.tar.gz" stream | cmp - target/aarch64-unknown-linux-gnu/release/stream
  extras+=(Stream-Linux-arm64-cli.tar.gz)
  image=Stream-CLI-aarch64.AppImage
  if [[ -f runs/linux/appimage.sha256 ]] && shasum -a 256 -c runs/linux/appimage.sha256; then
    install -m755 "runs/linux/$image" "$out/$image"
    cmp "runs/linux/$image" "$out/$image"
    extras+=("$image")
  elif [[ -f "$out/$image" ]]; then
    echo "AppImage anterior. Execute python3 linux/test-appimage-cli.py para atualizar." >&2
    exit 1
  fi
fi
if [[ -f target/x86_64-pc-windows-gnu/release/stream.exe ]]; then
  win=target/x86_64-pc-windows-gnu/release/stream.exe
  file "$win" | grep -q 'PE32+ executable.*x86-64'
  zip -q -j "$out/Stream-Windows-x64-cli.zip" "$win"
  unzip -p "$out/Stream-Windows-x64-cli.zip" stream.exe | cmp - "$win"
  extras+=(Stream-Windows-x64-cli.zip)
fi
python3 ferramentas/inventory.py
python3 ferramentas/mobile-source.py
cp docs/27-mobile.md "$out/GUIA.md"
(
  cd "$out"
  shasum -a 256 Stream-Mac.zip Stream-Simulator-arm64.zip Stream-Android-arm64-debug.apk Stream-Sources.zip DEPENDENCIES.json GUIA.md ${extras[@]+"${extras[@]}"} >SHA256SUMS
  shasum -a 256 -c SHA256SUMS
)
staging="$(mktemp -d "$PWD/target/verify.XXXXXX")"
trap 'rm -r "$staging"' EXIT
ditto -x -k "$out/Stream-Mac.zip" "$staging"
codesign --verify --deep --strict "$staging/Stream.app"
"$staging/Stream.app/Contents/MacOS/stream" route 127.0.0.1:4343
diff -qr target/Stream.app "$staging/Stream.app"
for method in ditto unzip; do
  mkdir "$staging/$method"
  if [[ "$method" == ditto ]]; then
    ditto -x -k "$out/Stream-Simulator-arm64.zip" "$staging/$method"
  else
    unzip -q "$out/Stream-Simulator-arm64.zip" -d "$staging/$method"
  fi
  codesign --verify --deep --strict "$staging/$method/Stream.app"
  diff -qr target/ios/Build/Products/Debug-iphonesimulator/Stream.app "$staging/$method/Stream.app"
done
unzip -tq "$out/Stream-Simulator-arm64.zip"
unzip -tq "$out/Stream-Android-arm64-debug.apk"
