#!/bin/bash
# Reproduce headless Linux tests from Apple Silicon. No persistent guest state.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -s) == Darwin && $(uname -m) == arm64 ]]
mkdir -p target/linux-deb/sysroot runs/mac
rustup target add aarch64-unknown-linux-gnu
python3 linux/fetch.py
root="$PWD/target/linux-deb"
printf '#!/bin/sh\nexec zig ar "$@"\n' >"$root/ar"
chmod +x "$root/ar"
cat > target/linux-deb/cc <<'EOF'
#!/bin/bash
set -eu
args=()
for i in "$@"; do
  case "$i" in
    -Wl,--fix-cortex-a53-843419|--target=aarch64-unknown-linux-gnu|--target=aarch64-linux-gnu) continue ;;
    *) args+=("$i") ;;
  esac
done
exec zig cc -target aarch64-linux-gnu.2.38 "${args[@]}"
EOF
sed 's/zig cc/zig c++/' target/linux-deb/cc >target/linux-deb/cxx
chmod +x target/linux-deb/{cc,cxx}

cat >target/linux-deb/zig.cmake <<'EOF'
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR aarch64)
set(CMAKE_C_COMPILER "${CMAKE_CURRENT_LIST_DIR}/cc")
set(CMAKE_CXX_COMPILER "${CMAKE_CURRENT_LIST_DIR}/cxx")
set(CMAKE_AR "${CMAKE_CURRENT_LIST_DIR}/ar" CACHE FILEPATH "" FORCE)
set(CMAKE_RANLIB "${CMAKE_CURRENT_LIST_DIR}/ranlib" CACHE FILEPATH "" FORCE)
EOF
printf '#!/bin/sh\nexec zig ar s "$@"\n' >target/linux-deb/ranlib
chmod +x target/linux-deb/ranlib

set -e
root="$PWD/target/linux-deb"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$root/cc"
export CC_aarch64_unknown_linux_gnu="$root/cc"
export CXX_aarch64_unknown_linux_gnu="$root/cxx"
export AR_aarch64_unknown_linux_gnu="$root/ar"
export PKG_CONFIG_SYSROOT_DIR_aarch64_unknown_linux_gnu="$root/sysroot"
export PKG_CONFIG_LIBDIR_aarch64_unknown_linux_gnu="$root/sysroot/usr/lib/aarch64-linux-gnu/pkgconfig"
export CMAKE_TOOLCHAIN_FILE_aarch64_unknown_linux_gnu="$root/zig.cmake"
export CARGO_BUILD_JOBS=4
cargo build --release --locked -p stream --bin stream --target aarch64-unknown-linux-gnu >runs/mac/linux-cli.log 2>&1
file target/aarch64-unknown-linux-gnu/release/stream
cargo test --no-run --locked --workspace --target aarch64-unknown-linux-gnu --message-format=json > runs/mac/linux-test-binaries.jsonl 2>runs/mac/linux-tests-build.log
tail -3 runs/mac/linux-tests-build.log
rustc --edition 2024 -C linker="$root/cc" --target aarch64-unknown-linux-gnu linux/guest_link.rs -o "$root/guest-link"
swiftc linux/TestVM.swift -o "$root/boot"
codesign --force -s - --entitlements linux/virtualization.plist "$root/boot"
python3 linux/guest.py
if [[ ! -f "$root/ffmpeg-9.0.2/ffmpeg" ]]; then
(
bsdtar -xf "$root/ffmpeg.tar.xz" -C "$root"
set -e
root="$PWD/target/linux-deb"
llvm="${LLVM_BIN:-/opt/homebrew/opt/llvm@22/bin}"
export PKG_CONFIG_SYSROOT_DIR="$root/sysroot"
export PKG_CONFIG_LIBDIR="$root/sysroot/usr/lib/aarch64-linux-gnu/pkgconfig"
cd "$root/ffmpeg-9.0.2"
./configure --enable-cross-compile --target-os=linux --arch=aarch64 --cc="$root/cc" --cxx="$root/cxx" --ld="$root/cc" --ar="$llvm/llvm-ar" --ranlib="$llvm/llvm-ranlib" --nm="$llvm/llvm-nm" --strip="$llvm/llvm-strip" --host-cc=/usr/bin/clang --pkg-config=pkg-config --pkg-config-flags=--static --disable-autodetect --disable-everything --disable-doc --disable-network --disable-debug --disable-ffprobe --disable-ffplay --enable-gpl --enable-libx264 --enable-libopus --enable-ffmpeg --enable-protocol=file,pipe --enable-indev=lavfi --enable-filter=testsrc2,sine,color,format,aformat,aresample,scale,fps,anull,null,atrim,trim --enable-encoder=libx264,libopus,wrapped_avframe,pcm_s16le --enable-decoder=h264,libopus,opus,wrapped_avframe,pcm_s16le,rawvideo,pcm_f32le --enable-demuxer=mpegts,yuv4mpegpipe --enable-muxer=mpegts,null --enable-parser=h264,opus --enable-bsf=h264_mp4toannexb >../configure.log 2>&1

# Zig detects a sysctl symbol despite the missing sys/sysctl.h on Linux.
sed -i '' 's/^#define HAVE_SYSCTL 1$/#define HAVE_SYSCTL 0/' config.h
make -j4 ffmpeg >../make.log 2>&1
)
fi
for mode in media linux-host mac-host; do python3 linux/guest.py "$mode"; done
