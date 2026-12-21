#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
mkdir -p target/mac-client-test
cp macos/Client.swift target/mac-client-test/main.swift
swiftc -DCLIENT_TEST target/mac-client-test/main.swift macos/ClientTest.swift macos/Diagnostics.swift \
  mobile/ios/Stream/AccessForm.swift macos/Host.swift macos/Room.swift macos/StreamAddress.swift macos/SavedDevices.swift -o target/test-client
target/test-client
