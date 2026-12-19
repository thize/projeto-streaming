#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
mkdir -p target/release
export MACOSX_DEPLOYMENT_TARGET=13.0
swiftc -O -parse-as-library macos/Capture.swift -o target/release/screen-host
clang++ -O2 -std=c++17 -fobjc-arc macos/MetalPlayer.mm -framework GameController -framework Cocoa -framework CoreImage -framework CoreVideo -framework Metal -framework MetalKit -framework QuartzCore $(pkg-config --cflags --libs libavcodec libavformat libavutil) -o target/release/metal-player
swiftc -O macos/PeerVault.swift -o target/release/peer-vault
swiftc -O macos/GameInput.swift -o target/release/game-input
for bin in screen-host metal-player peer-vault game-input stream launcher; do
  codesign --force --sign "${STREAM_SIGN_IDENTITY:--}" "target/release/$bin"
  codesign --verify --strict "target/release/$bin"
done

