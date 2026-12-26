#!/bin/bash
# Builds dist/local/Stream-<arch>.AppImage. Run it inside linux/Containerfile: the result then works on
# any distribution with glibc 2.39 or newer. Outside of it, it needs the glibc of this machine.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Linux ]] || { echo 'Compile no Linux'; exit 1; }
for binary in cargo cc patchelf pkg-config python3 curl gpgv; do
  command -v "$binary" >/dev/null || { echo "Ausente $binary"; exit 1; }
done
arch="$(uname -m)"
target="${CARGO_TARGET_DIR:-target}"
[[ -n "${STREAM_SKIP_TESTS:-}" ]] || cargo test --locked --workspace
cargo build --locked --release -p stream --features ui
mkdir -p "$target" dist/local
app="$(mktemp -d "$PWD/$(realpath --relative-to="$PWD" "$target")/Stream.XXXXXX")"
trap 'rm -rf "$app"' EXIT
chmod 755 "$app"
mkdir -p "$app/usr/bin/native" "$app/usr/libexec" "$app/usr/share/stream"
install -m755 "$target"/release/{stream,launcher} "$app/usr/bin"
bash linux/player/build.sh "$app/usr/bin/native"
bash linux/capture/build.sh "$app/usr/bin/native"
ffmpeg="$(pkg-config --variable=prefix libavcodec)/bin/ffmpeg"
[[ ! -x "$ffmpeg" ]] || install -m755 "$ffmpeg" "$app/usr/libexec/ffmpeg"
strip "$app/usr/bin/"{stream,launcher} "$app/usr/bin/native/"*
python3 linux/collect-libs.py "$app"
python3 linux/notices.py "$app"
install -m644 linux/60-stream-uinput.rules "$app/usr/share/stream/"
install -m644 LICENSE linux/update.sh "$app/usr/share/stream/"
install -m755 linux/AppRun "$app"
cp linux/stream.{desktop,svg} "$app/"
tools="$target/appimage-tools"
mkdir -p "$tools"
get() { [[ -s "$2" ]] || curl --proto '=https' -fsSL --retry 3 "$1" -o "$2"; }
# The interface needs at least one font, and a minimal system has none.
fonts=dejavu-fonts-ttf-2.37
get "https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_2_37/$fonts.tar.bz2" "$tools/$fonts.tar.bz2"
echo "fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7  $tools/$fonts.tar.bz2" | sha256sum -c --quiet
mkdir "$app/usr/share/stream/fonts"
tar -xjf "$tools/$fonts.tar.bz2" -C "$app/usr/share/stream/fonts" --strip-components=1 "$fonts/LICENSE"
tar -xjf "$tools/$fonts.tar.bz2" -C "$app/usr/share/stream/fonts" --strip-components=2 \
  "$fonts/ttf/"{DejaVuSans,DejaVuSans-Bold,DejaVuSansMono}.ttf
"$app/usr/bin/native/stream-player" --self-test
"$app/usr/bin/native/stream-capture" --self-test
STREAM_SECONDS=3 "$app/AppRun" check

case "$arch" in
  x86_64) tool_sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 ;;
  aarch64) tool_sha=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158 ;;
  *) echo "Arquitetura $arch sem ferramenta de empacotamento"; exit 1 ;;
esac
get "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage" "$tools/appimagetool"
echo "$tool_sha  $tools/appimagetool" | sha256sum -c --quiet
chmod +x "$tools/appimagetool"
# The runtime has no numbered releases, so its signature is checked instead of a fixed digest.
runtime=https://github.com/AppImage/type2-runtime/releases/download/continuous
get "$runtime/runtime-$arch" "$tools/runtime-$arch"
get "$runtime/runtime-$arch.sig" "$tools/runtime-$arch.sig"
get "$runtime/signing-pubkey.asc" "$tools/signing-pubkey.asc"
echo "db8b615eb5bbf5e8418d52906b4a492960926370e2c5041ad6acaccda56ef0c6  $tools/signing-pubkey.asc" | sha256sum -c --quiet
gpg --batch --yes --dearmor -o "$tools/signing-pubkey.gpg" "$tools/signing-pubkey.asc"
gpgv --keyring "$(realpath "$tools/signing-pubkey.gpg")" "$tools/runtime-$arch.sig" "$tools/runtime-$arch"

output="dist/local/Stream-$arch.AppImage"
ARCH="$arch" APPIMAGE_EXTRACT_AND_RUN=1 "$tools/appimagetool" --no-appstream \
  --runtime-file "$tools/runtime-$arch" "$app" "$output"
(cd dist/local && sha256sum "$(basename "$output")" | tee "$(basename "$output").sha256")
