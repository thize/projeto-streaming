#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
SIGN_ID="${STREAM_SIGN_IDENTITY:-$(sh macos/ensure-signing-identity.sh)}"
app=target/Stream.app
bin="$app/Contents/MacOS"
mkdir -p "$bin"
sh macos/icon.sh
cp macos/Info.plist "$app/Contents/"
mkdir -p target/mac-client
cp macos/Client.swift target/mac-client/main.swift
swiftc -O target/mac-client/main.swift macos/Diagnostics.swift mobile/ios/Stream/AccessForm.swift macos/PermissionGuide.swift macos/Host.swift macos/Theme.swift macos/Shell.swift macos/ClientViews.swift macos/LogsPage.swift macos/CommandPalette.swift macos/StreamAddress.swift macos/SavedDevices.swift macos/Profiles.swift macos/ResolutionCatalog.swift -o "$bin/StreamClient"
for tool in stream metal-player peer-vault game-input screen-host; do
  cp "target/release/$tool" "$bin/"
  codesign --force --sign "$SIGN_ID" "$bin/$tool"
done
codesign --force --sign "$SIGN_ID" --identifier local.stream.desktop "$app"
codesign --verify --deep --strict "$app"
