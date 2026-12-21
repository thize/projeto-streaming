#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
mkdir -p target/release
export MACOSX_DEPLOYMENT_TARGET=13.0
SIGN_ID="${STREAM_SIGN_IDENTITY:-$(sh macos/ensure-signing-identity.sh)}"
export STREAM_SIGN_IDENTITY="$SIGN_ID"
clang -c -O2 -fobjc-arc macos/VirtualDisplay.m -o target/release/VirtualDisplay.o
swiftc -O -parse-as-library -import-objc-header macos/VirtualDisplay.h macos/Capture.swift target/release/VirtualDisplay.o -framework CoreGraphics -framework Foundation -o target/release/screen-host
clang++ -O2 -std=c++17 -fobjc-arc macos/MetalPlayer.mm -framework ApplicationServices -framework GameController -framework CoreHaptics -framework Cocoa -framework CoreImage -framework CoreMedia -framework CoreVideo -framework VideoToolbox -framework Metal -framework MetalKit -framework QuartzCore $(pkg-config --cflags --libs libavcodec libavformat libavutil) -o target/release/metal-player
swiftc -O macos/PeerVault.swift -o target/release/peer-vault
mkdir -p target/mac-input
cp macos/GameInput.swift target/mac-input/main.swift
swiftc -O target/mac-input/main.swift macos/GameInputGate.swift -o target/release/game-input
for bin in screen-host metal-player peer-vault game-input stream launcher; do
  codesign --force --sign "$SIGN_ID" "target/release/$bin"
  codesign --verify --strict "target/release/$bin"
done

sh macos/package-client.sh
