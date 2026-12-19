#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
test "$(uname -s)" = Darwin || { echo "Execute no macOS"; exit 1; }
for app in cargo swiftc clang++ ffmpeg pkg-config codesign; do
  command -v "$app" >/dev/null || { echo "Dependência ausente $app"; exit 1; }
done
pkg-config --exists libavcodec libavformat libavutil
cargo test --locked --all-features
cargo build --locked --release --features ui
sh macos/build.sh
cd target/release
./stream route 127.0.0.1:4343
./stream route '[::1]:4343'
STREAM_SECONDS=5 STREAM_RTP=1 ./stream check
STREAM_SECONDS=5 STREAM_RELIABLE=1 ./stream check
echo "Testes sem interface concluídos. Siga 24-macos.md para validar permissões e Metal."
