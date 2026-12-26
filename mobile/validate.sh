#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo test --locked -p stream-mobile -p stream-access
python3 mobile/ios/test_device_build.py
python3 mobile/android/test_audio_metrics.py
if [[ "${STREAM_EXTENDED:-}" == 1 ]]; then
  bash mobile/bridge-test.sh
  cargo build --locked --release -p stream-mobile --lib
  cargo build --locked --release -p stream --bin stream
  python3 mobile/bridge-live-test.py
  cargo build --locked -p stream --bin stream
  python3 mobile/bridge-text.py
  python3 mobile/bridge-text.py --host target/release/stream --without-fixture
fi
swiftc mobile/ios/Stream/TextMailbox.swift mobile/ios/TextMailboxTest.swift -o target/test-ios-mailbox
target/test-ios-mailbox
swiftc -O mobile/ios/Stream/PlaybackStats.swift mobile/ios/PlaybackStatsTest.swift -o target/test-ios-playback
target/test-ios-playback
swiftc mobile/ios/Stream/SessionBitrate.swift mobile/ios/SessionBitrateTest.swift -o target/test-ios-bitrate
target/test-ios-bitrate
swiftc mobile/ios/Stream/Registration.swift mobile/ios/RegistrationTest.swift -o target/test-ios-registration
target/test-ios-registration
swiftc mobile/ios/Stream/AccessForm.swift mobile/ios/AccessFormTest.swift -o target/test-ios-access
target/test-ios-access
swiftc mobile/ios/Stream/EnergyLog.swift mobile/ios/EnergyLogTest.swift -o target/test-ios-energy
target/test-ios-energy
python3 ferramentas/g08-field-test.py
swiftc mobile/ios/Stream/Preferences.swift mobile/ios/PreferencesTest.swift -o target/preferences-test
target/preferences-test
swiftc mobile/ios/Stream/ComputerProfile.swift mobile/ios/ProfileTest.swift -o target/test-ios-profile
target/test-ios-profile
swiftc mobile/ios/Stream/Discovery.swift mobile/ios/DiscoveryTest.swift -o target/test-ios-discovery
target/test-ios-discovery
swiftc mobile/ios/Stream/InputState.swift mobile/ios/InputStateTest.swift -o target/test-ios-input
target/test-ios-input
mobile/ios/build.sh
mobile/ios/build.sh iphoneos
mobile/android/build.sh
(
  cd mobile/android
  export JAVA_HOME="${JAVA_HOME:-/Applications/Android Studio.app/Contents/jbr/Contents/Home}"
  export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
  ./gradlew :app:testDebugUnitTest :app:lintDebug
)
if [[ "${STREAM_EXTENDED:-}" == 1 ]]; then python3 ferramentas/j06-interop.py; fi
if [[ -n "${STREAM_SIMULATOR:-}" ]]; then
  python3 mobile/ios/smoke.py "$STREAM_SIMULATOR"
  if [[ "${STREAM_EXTENDED:-}" == 1 ]]; then
    python3 mobile/ios/smoke.py "$STREAM_SIMULATOR" hevc --ipv6 --economy
    python3 mobile/ios/smoke.py "$STREAM_SIMULATOR" h264 --ipv6 --economy --energy-interval
    python3 mobile/ios/pair-smoke.py "$STREAM_SIMULATOR" --synthetic
    python3 mobile/ios/pair-multiple.py "$STREAM_SIMULATOR"
    python3 mobile/ios/password-smoke.py "$STREAM_SIMULATOR"
    python3 mobile/ios/guest-smoke.py "$STREAM_SIMULATOR" --synthetic
    python3 mobile/ios/guest-smoke.py "$STREAM_SIMULATOR" --synthetic --temporary
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR"
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR" --direct --no-build
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR" --scroll --no-build
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR" --scroll --direct --no-build
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR" --catalog-denied --no-build
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR" --catalog --no-build
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR" --text-denied --no-build
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR" --text --no-build
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR" --resume --no-build
    python3 mobile/ios/session-ui.py "$STREAM_SIMULATOR" --transfer
    (cd mobile/ios && xcodebuild test -project Stream.xcodeproj -scheme Stream \
      -destination "platform=iOS Simulator,id=$STREAM_SIMULATOR" -derivedDataPath ../../target/ios \
      -parallel-testing-enabled NO -only-testing:StreamUITests/HomeTests)
  fi
fi
if [[ -n "${STREAM_EMULATOR:-}" ]]; then
  python3 mobile/android/smoke.py "$STREAM_EMULATOR"
  if [[ "${STREAM_EXTENDED:-}" == 1 ]]; then
    python3 mobile/android/text-quic.py "$STREAM_EMULATOR"
    python3 mobile/android/access-ui.py "$STREAM_EMULATOR"
    python3 mobile/android/smoke.py "$STREAM_EMULATOR" --installed --no-screenshots --audio-track
    python3 mobile/android/pause-ui.py "$STREAM_EMULATOR"
    python3 mobile/android/pause-ui.py "$STREAM_EMULATOR" --unplug
    python3 mobile/android/smoke.py "$STREAM_EMULATOR" --installed --no-screenshots --economy
    python3 mobile/android/smoke.py "$STREAM_EMULATOR" --installed --no-screenshots --replace-surface
    python3 mobile/android/smoke.py "$STREAM_EMULATOR" --installed --no-screenshots --replace-surface --hevc --normal-decoder
  fi
fi
