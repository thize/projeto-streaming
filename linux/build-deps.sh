#!/bin/bash
# Builds the pinned FFmpeg and SDL3 that travel inside the AppImage. Distributions ship versions too
# far apart (Ubuntu 24.04 has no SDL3 at all) for one binary to link against all of them.
set -euo pipefail
prefix="${1:?use: build-deps.sh PREFIX}"
jobs="${JOBS:-$(( ($(nproc) + 1) / 2 ))}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"

FFMPEG=9.1
FFMPEG_SHA=1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433
SDL=3.4.22
SDL_SHA=60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427
# Headers of the 12.2 interface keep NVENC working from driver 550 on.
NVCODEC_TAG=n12.2.72.0
NVCODEC_COMMIT=c69278340ab1d5559c7d7bf0edf615dc33ddbba7

fetch() {
  curl --proto '=https' -fsSL --retry 3 --max-time 600 "$1" -o "$2"
  echo "$3  $2" | sha256sum -c --quiet
}

fetch "https://github.com/libsdl-org/SDL/releases/download/release-$SDL/SDL3-$SDL.tar.gz" sdl.tar.gz "$SDL_SHA"
tar -xzf sdl.tar.gz
cmake -S "SDL3-$SDL" -B sdl -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$prefix" \
  -DCMAKE_INSTALL_LIBDIR=lib -DSDL_STATIC=OFF -DSDL_TESTS=OFF -DSDL_EXAMPLES=OFF -DSDL_KMSDRM=ON \
  -DSDL_WAYLAND=ON -DSDL_X11=ON -DSDL_PIPEWIRE=ON >/dev/null
cmake --build sdl -j "$jobs"
cmake --install sdl >/dev/null

git clone -q --depth 1 --branch "$NVCODEC_TAG" https://github.com/FFmpeg/nv-codec-headers nv
test "$(git -C nv rev-parse HEAD)" = "$NVCODEC_COMMIT"
make -C nv PREFIX="$prefix" install >/dev/null
licenses="$prefix/share/licenses" # SDL already left its own there
mkdir -p "$licenses/FFmpeg" "$licenses/nv-codec-headers"
sed '/\*\//q' nv/include/ffnvcodec/nvEncodeAPI.h >"$licenses/nv-codec-headers/LICENSE.txt"
export PKG_CONFIG_PATH="$prefix/lib/pkgconfig:${PKG_CONFIG_PATH:-}"

fetch "https://ffmpeg.org/releases/ffmpeg-$FFMPEG.tar.xz" ffmpeg.tar.xz "$FFMPEG_SHA"
tar -xJf ffmpeg.tar.xz
cd "ffmpeg-$FFMPEG"
# Only what the session uses: fewer libraries to carry and less code reading data from the network.
./configure --prefix="$prefix" --enable-shared --disable-static --disable-doc --disable-ffplay \
  --enable-gpl --enable-version3 --disable-autodetect --disable-everything --disable-network \
  --enable-libx264 --enable-libopus --enable-libdrm --enable-vaapi --enable-v4l2-m2m \
  --enable-ffnvcodec --enable-nvenc --enable-nvdec --enable-cuvid \
  --enable-libxcb --enable-libxcb-shm --enable-libxcb-xfixes --enable-pthreads \
  --enable-encoder=libx264,h264_nvenc,hevc_nvenc,av1_nvenc,h264_vaapi,hevc_vaapi,av1_vaapi,h264_v4l2m2m,libopus,aac,pcm_s16le,rawvideo,wrapped_avframe \
  --enable-decoder=h264,hevc,av1,h264_v4l2m2m,hevc_v4l2m2m,opus,aac,pcm_s16le,rawvideo,wrapped_avframe \
  --enable-hwaccel=h264_vaapi,hevc_vaapi,av1_vaapi,h264_nvdec,hevc_nvdec,av1_nvdec \
  --enable-parser=h264,hevc,av1,opus,aac \
  --enable-demuxer=mpegts,matroska,h264,hevc,av1,obu,rawvideo,yuv4mpegpipe,pcm_s16le \
  --enable-muxer=mpegts,matroska,h264,hevc,obu,null,rawvideo,pcm_s16le,pipe \
  --enable-bsf=h264_mp4toannexb,hevc_mp4toannexb,h264_metadata,hevc_metadata,av1_metadata,extract_extradata,dump_extra,av1_frame_merge,av1_frame_split,aac_adtstoasc \
  --enable-protocol=pipe,file,fd --enable-indev=lavfi,xcbgrab --enable-outdev= \
  --enable-filter=testsrc2,testsrc,color,sine,anullsrc,scale,format,aformat,aresample,fps,null,anull,hwupload,hwdownload,hwmap,scale_vaapi,buffer,buffersink,abuffer,abuffersink,drawbox,realtime,arealtime,psnr,ssim \
  >/dev/null || { tail -20 ffbuild/config.log >&2; exit 1; }
make -j "$jobs" >/dev/null
make install >/dev/null
cp COPYING.GPLv3 LICENSE.md CREDITS "$licenses/FFmpeg"
cat >"$licenses/SOURCES.txt" <<SOURCES
Stream https://github.com/thize/projeto-streaming
FFmpeg $FFMPEG https://ffmpeg.org/releases/ffmpeg-$FFMPEG.tar.xz sha256 $FFMPEG_SHA (options in linux/build-deps.sh)
SDL $SDL https://github.com/libsdl-org/SDL/releases/download/release-$SDL/SDL3-$SDL.tar.gz sha256 $SDL_SHA
nv-codec-headers $NVCODEC_TAG https://github.com/FFmpeg/nv-codec-headers commit $NVCODEC_COMMIT
SOURCES
