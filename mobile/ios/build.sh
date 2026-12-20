#!/bin/bash
set -eu
cd "$(dirname "$0")"
xcodegen generate
signing=NO
if [[ "${1:-iphonesimulator}" == iphonesimulator ]]; then signing=YES; fi
xcodebuild -project Stream.xcodeproj -scheme Stream -configuration "${CONFIGURATION:-Debug}" -sdk "${1:-iphonesimulator}" -derivedDataPath ../../target/ios ARCHS=arm64 CODE_SIGNING_ALLOWED="$signing" build
