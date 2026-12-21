#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
app=target/Stream.app
bin="$app/Contents/MacOS"
mkdir -p "$bin"
sh macos/icon.sh
cp macos/Info.plist "$app/Contents/"
mkdir -p target/mac-client
cp macos/Client.swift target/mac-client/main.swift
swiftc -O target/mac-client/main.swift macos/Diagnostics.swift mobile/ios/Stream/AccessForm.swift macos/Host.swift macos/Room.swift macos/StreamAddress.swift macos/SavedDevices.swift -o "$bin/StreamClient"
for tool in stream metal-player peer-vault game-input screen-host; do
  cp "target/release/$tool" "$bin/"
  codesign --force --sign "${STREAM_SIGN_IDENTITY:--}" "$bin/$tool"
done
codesign --force --sign "${STREAM_SIGN_IDENTITY:--}" "$app"
codesign --verify --deep --strict "$app"
