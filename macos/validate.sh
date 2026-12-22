#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
test "$(uname -s)" = Darwin || { echo "Execute no macOS"; exit 1; }
for app in cargo swiftc clang++ ffmpeg ffprobe pkg-config codesign; do
  command -v "$app" >/dev/null || { echo "Dependência ausente $app"; exit 1; }
done
pkg-config --exists libavcodec libavformat libavutil
cargo test --locked --all-features
cargo build --locked --release --features ui
sh macos/build.sh
sh macos/test-client.sh
sh macos/test-device-access.sh
sh macos/test-adaptive-panel.sh
sh macos/test-text.sh
python3 macos/test-encoder.py
python3 macos/soak-report-test.py
swiftc macos/GameInputGate.swift macos/GameInputGateTest.swift -o target/test-game-input
target/test-game-input
swiftc macos/Diagnostics.swift macos/DiagnosticsTest.swift -o target/test-diagnostics
target/test-diagnostics
clang++ -std=c++17 -fobjc-arc macos/VideoLayoutTest.mm -framework Cocoa -framework CoreImage -framework Metal -o target/test-video-layout
target/test-video-layout
clang++ -O2 -std=c++17 -fobjc-arc macos/MetalResizeTest.mm -framework ApplicationServices -framework GameController -framework CoreHaptics -framework Cocoa -framework CoreImage -framework CoreMedia -framework CoreVideo -framework VideoToolbox -framework Metal -framework MetalKit -framework QuartzCore $(pkg-config --cflags --libs libavcodec libavformat libavutil) -o target/test-metal-resize
target/test-metal-resize
clang++ -std=c++17 -fobjc-arc macos/DesktopInputTest.mm -framework ApplicationServices -framework GameController -framework CoreHaptics -framework Cocoa -o target/test-desktop-input
target/test-desktop-input
swiftc macos/Theme.swift macos/Host.swift macos/StreamAddress.swift macos/HostPanelTest.swift -o target/test-host-panel
target/test-host-panel
bash windows/test-capture-route.sh
swiftc mobile/ios/Stream/SessionBitrate.swift mobile/ios/SessionBitrateTest.swift -o target/test-ios-bitrate
target/test-ios-bitrate
swiftc mobile/ios/Stream/Registration.swift mobile/ios/RegistrationTest.swift -o target/test-ios-registration
target/test-ios-registration
swiftc mobile/ios/Stream/Discovery.swift mobile/ios/DiscoveryTest.swift -o target/test-discovery
target/test-discovery
swiftc mobile/ios/Stream/Preferences.swift mobile/ios/PreferencesTest.swift -o target/test-ios-preferences
target/test-ios-preferences
swiftc mobile/ios/Stream/ComputerProfile.swift mobile/ios/ProfileTest.swift -o target/test-ios-profile
target/test-ios-profile
swiftc mobile/ios/Stream/InputState.swift mobile/ios/InputStateTest.swift -o target/test-ios-input
target/test-ios-input
swiftc mobile/ios/Stream/AppCatalog.swift mobile/ios/AppCatalogTest.swift -o target/test-ios-catalog
target/test-ios-catalog
swiftc mobile/ios/Stream/EnergyLog.swift mobile/ios/EnergyLogTest.swift -o target/test-ios-energy
target/test-ios-energy
swiftc mobile/ios/Stream/GamepadBridge.swift mobile/ios/GamepadBridgeTest.swift -o target/test-ios-gamepad
target/test-ios-gamepad
swiftc mobile/ios/Stream/ScancodeMap.swift mobile/ios/ScancodeMapTest.swift -framework GameController -o target/test-ios-scancode
target/test-ios-scancode
swiftc mobile/ios/Stream/VirtualCameraFrame.swift mobile/ios/VirtualCameraFrameTest.swift -framework CoreImage -framework ImageIO -o target/test-ios-virtual-camera
target/test-ios-virtual-camera
swiftc mobile/ios/Stream/PlaybackStats.swift mobile/ios/PlaybackStatsTest.swift -o target/test-ios-playback-stats
target/test-ios-playback-stats
swiftc mobile/ios/Stream/PlaybackStats.swift mobile/ios/Stream/StreamOverlayModel.swift mobile/ios/StreamOverlayTest.swift -o target/test-ios-overlay
target/test-ios-overlay
python3 ferramentas/m2-dxgi-test.py
python3 ferramentas/g08-field-test.py
python3 macos/test-guest.py --synthetic
python3 macos/test-refusal.py
python3 macos/test-reconnect.py
python3 mobile/bridge-termination.py
cd target/release
./stream route 127.0.0.1:4343
./stream route '[::1]:4343'
STREAM_SECONDS=5 STREAM_RTP=1 ./stream check
STREAM_SECONDS=5 STREAM_RELIABLE=1 ./stream check
echo "Testes sem interface concluídos. Siga 24-macos.md para validar permissões e Metal."
