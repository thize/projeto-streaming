#!/bin/bash
# Local, unsigned build products for inspection before device provisioning.
set -euo pipefail
cd "$(dirname "$0")/.."
export JAVA_HOME="${JAVA_HOME:-/Applications/Android Studio.app/Contents/jbr/Contents/Home}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
tools="$ANDROID_HOME/build-tools/36.0.0"
out="$PWD/dist/local/stream-0.2.0-unsigned"
if [[ $# == 0 ]]; then
  CONFIGURATION=Release bash mobile/ios/build.sh iphoneos
  (cd mobile/android && ./gradlew --max-workers=3 :app:assembleRelease :app:bundleRelease :app:testDebugUnitTest :app:lintRelease)
elif [[ $# != 1 || "$1" != --package-only ]]; then
  echo "Usage: mobile/candidates.sh [--package-only]" >&2
  exit 2
fi
ios=target/ios/Build/Products/Release-iphoneos/Stream.app
android=mobile/android/app/build/outputs
apk="$android/apk/release/app-release-unsigned.apk"
bundle="$android/bundle/release/app-release.aab"
[[ "$(plutil -extract CFBundleIdentifier raw "$ios/Info.plist")" == local.stream.mobile ]]
[[ "$(plutil -extract DTPlatformName raw "$ios/Info.plist")" == iphoneos ]]
[[ ! -e "$ios/embedded.mobileprovision" ]]
lipo -verify_arch arm64 "$ios/Stream"
tmp="$(mktemp -d "$PWD/target/mobile-release.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
strings "$ios/Stream" >"$tmp/symbols"
if grep -Eq 'STREAM_TEST_PAD|STREAM_TEST_PROFILES|STREAM_TEST_START_HOME|STREAM_TEST_SEED|STREAM_TEST_TOKEN|STREAM_UI_CATALOG|STREAM_UI_OFFLINE|STREAM_AUDIO_PROBE' "$tmp/symbols"; then exit 1; fi
"$tools/aapt" dump badging "$apk" >"$tmp/android"
grep -q "^package: name='local.stream.mobile'" "$tmp/android"
if grep -q '^application-debuggable' "$tmp/android"; then exit 1; fi
"$tools/zipalign" -c -P 16 4 "$apk"
unzip -tq "$apk"
unzip -tq "$bundle"
python3 mobile/android/check-native.py "$apk" "$bundle"
mkdir -p "$out"
ditto -c -k --norsrc --noextattr --noacl --keepParent "$ios" "$out/Stream-iOS-arm64-unsigned.zip"
unzip -q "$out/Stream-iOS-arm64-unsigned.zip" -d "$tmp"
diff -qr "$ios" "$tmp/Stream.app"
cp "$apk" "$out/Stream-Android-arm64-unsigned.apk"
cp "$bundle" "$out/Stream-Android-arm64-unsigned.aab"
(cd "$out" && shasum -a 256 Stream-iOS-arm64-unsigned.zip Stream-Android-arm64-unsigned.{apk,aab} >SHA256SUMS && shasum -a 256 -c SHA256SUMS)
