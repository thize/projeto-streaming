#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=13.0
mkdir -p target/mac-client-test
cp macos/Client.swift target/mac-client-test/main.swift
swiftc -DCLIENT_TEST target/mac-client-test/main.swift macos/ClientTest.swift macos/Diagnostics.swift \
  mobile/ios/Stream/AccessForm.swift macos/PermissionGuide.swift macos/Host.swift macos/Theme.swift macos/Shell.swift macos/ClientViews.swift macos/LogsPage.swift macos/CommandPalette.swift macos/StreamAddress.swift macos/SavedDevices.swift macos/Profiles.swift macos/ResolutionCatalog.swift -o target/test-client
target/test-client
