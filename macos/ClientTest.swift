import Cocoa

enum ClientTest {
    static func run(_ client: Client) {
        let suiteName = "local.stream.test.client.\(UUID().uuidString)"
        let testDefaults = UserDefaults(suiteName: suiteName)!
        defer { testDefaults.removePersistentDomain(forName: suiteName) }
        client.defaults = testDefaults
        client.savedDevices = SavedDeviceStore(defaults: testDefaults)

        // Legacy guest & manual validation boundaries remain intact.
        for value in ["", "12345678901", "1234567890á", "test-only-pass ", "test-only-\npass", String(repeating: "a", count: 129)] {
            precondition(AccessForm.code(value, guest: true) == nil)
        }
        for n in [12, 128] {
            let value = String(repeating: "~", count: n)
            precondition(AccessForm.code(value, guest: true) == "pw:" + value)
        }
        precondition(AccessForm.code("pw:test-only-pass", guest: false) == nil)
        precondition(AccessForm.code(" pairing abc.xyz\n", guest: false) == "abc.xyz")
        precondition(AccessForm.code("", guest: false) == "")

        // Artemis launch arguments (PIN default vs Permanent Password vs legacy manual).
        client.useHostPassword.state = .off
        client.token.isHidden = true
        let artemisArgs = client.launchArguments(endpoint: "192.168.1.50:4343", record: "pc-192-168-1-50")
        precondition(artemisArgs.prefix(2) == ["connect-artemis", "192.168.1.50:4343"])

        client.useHostPassword.state = .on
        let pwArgs = client.launchArguments(endpoint: "192.168.1.50:4343", record: "pc-192-168-1-50")
        precondition(pwArgs.prefix(2) == ["connect-password", "192.168.1.50:4343"])
        client.useHostPassword.state = .off

        client.token.isHidden = false
        let legacyArgs = client.launchArguments(endpoint: "192.168.1.50:4343", record: "pc-192-168-1-50")
        precondition(legacyArgs == ["mac-client", "192.168.1.50:4343", "pc-192-168-1-50"])
        client.token.isHidden = true

        // Client settings persist and are NEVER wiped by IP changes, mode changes, or session finish.
        client.loadPersistedClientSettings()
        // Mode selector switches Normal (Desktop 4:4:4 + mouse 0 ms) vs Jogo (4:2:0 + relative mouse).
        client.sessionModeControl.selectedSegment = 0
        client.sessionModeChanged()
        precondition(client.yuv444Option.state == .on)
        precondition(client.mouseModePopup.indexOfSelectedItem == 0)
        precondition(client.audioFecOption.state == .on)
        precondition(client.vsyncOption.state == .off)
        precondition(client.clientVideoSummary().contains("Normal") && client.clientVideoSummary().contains("4:4:4"))
        let desktopEnv = client.sessionEnvironment()
        precondition(desktopEnv["STREAM_CLIENT_YUV444"] == "1")
        precondition(desktopEnv["STREAM_CLIENT_GAME_MODE"] == "0")
        precondition(desktopEnv["STREAM_CLIENT_AUDIO_FEC"] == "1")
        precondition(desktopEnv["STREAM_VSYNC"] == "0")
        precondition(desktopEnv["STREAM_FULLSCREEN"] == "0")
        precondition(desktopEnv["STREAM_SESSION_MODE"] == "desktop")

        client.fullscreenOption.state = .on
        client.toggleFullscreenOption(client.fullscreenOption)
        precondition(client.fullscreenPrefOption.state == .on)
        precondition(testDefaults.bool(forKey: "client.fullscreen") == true)
        precondition(client.clientVideoSummary().contains("Tela cheia"))
        precondition(client.sessionEnvironment()["STREAM_FULLSCREEN"] == "1")
        client.fullscreenPrefOption.state = .off
        client.toggleFullscreenOption(client.fullscreenPrefOption)
        precondition(client.fullscreenOption.state == .off)
        precondition(testDefaults.bool(forKey: "client.fullscreen") == false)
        client.fullscreenOption.state = .on
        client.toggleFullscreenOption(client.fullscreenOption)

        client.sessionModeControl.selectedSegment = 1
        client.sessionModeChanged()
        precondition(client.yuv444Option.state == .off)
        precondition(client.mouseModePopup.indexOfSelectedItem == 1)
        precondition(client.clientVideoSummary().contains("Jogo") && client.clientVideoSummary().contains("4:2:0"))

        client.resolutionPopup.selectItem(at: 3) // 1440p
        client.fpsPopup.selectItem(at: 3) // 120 fps
        client.bitratePopup.selectItem(at: 5) // 35 Mbps
        client.codecPopup.selectItem(at: 2) // HEVC
        client.hdrOption.state = .on
        client.matchDisplayOption.state = .on
        client.mouseModePopup.selectItem(at: 1) // relative
        client.options[0].state = .on
        client.options[1].state = .on
        client.options[2].state = .on
        client.options[4].state = .on
        client.options[5].state = .on
        client.options[6].state = .on
        client.overlayOption.state = .on
        client.savePersistedClientSettings()

        precondition(testDefaults.string(forKey: "client.resolution") == "1440p")
        precondition(testDefaults.integer(forKey: "client.fps") == 120)
        precondition(testDefaults.integer(forKey: "client.bitrate") == 35000)
        precondition(testDefaults.string(forKey: "client.codec") == "hevc")
        precondition(testDefaults.bool(forKey: "client.hdr"))
        precondition(testDefaults.bool(forKey: "client.matchDisplay"))
        precondition(testDefaults.string(forKey: "client.sessionMode") == "game")
        precondition(testDefaults.bool(forKey: "client.yuv444") == false)
        precondition(testDefaults.bool(forKey: "client.audioFec") == true)
        precondition(testDefaults.string(forKey: "client.mouseMode") == "relative")
        precondition(client.clientVideoSummary().contains("1440P") && client.clientVideoSummary().contains("120 fps"))

        let edited = Notification(name: NSControl.textDidChangeNotification)
        client.ip.stringValue = "192.168.1.2"
        client.controlTextDidChange(edited)
        client.ip.stringValue = "192.168.1.9"
        client.controlTextDidChange(edited)
        precondition(client.options[1].state == .on && client.options[2].state == .on)
        precondition(client.options[4].state == .on && client.overlayOption.state == .on)
        precondition(testDefaults.bool(forKey: "client.clipboard"))
        precondition(testDefaults.bool(forKey: "client.overlay"))
        precondition(testDefaults.bool(forKey: "client.audio"))

        client.stage = "connected"
        client.finish(false)
        precondition(client.options[1].state == .on && client.options[2].state == .on)

        client.options[4].state = .on
        client.stage = "negotiating"
        client.finish(false)
        precondition(client.status.stringValue.contains("Exigir monitor específico no host"))
        precondition(!client.status.stringValue.contains("A conexão não pôde ser concluída."))
        client.stage = ""
        let sessionEnv = client.sessionEnvironment()
        precondition(sessionEnv["STREAM_CLIPBOARD"] == "1")
        precondition(sessionEnv["STREAM_MIC"] == "1")
        precondition(sessionEnv["STREAM_OVERLAY"] == "1")
        precondition(sessionEnv["STREAM_FULLSCREEN"] == "1")
        precondition(sessionEnv["STREAM_MOUSE"] == "relative")
        precondition(sessionEnv["STREAM_CLIENT_PROFILE"] == "1")
        precondition(sessionEnv["STREAM_CLIENT_WIDTH"] == "2560")
        precondition(sessionEnv["STREAM_CLIENT_HEIGHT"] == "1440")
        precondition(sessionEnv["STREAM_CLIENT_FPS"] == "120")
        precondition(sessionEnv["STREAM_CLIENT_KBPS"] == "35000")
        precondition(sessionEnv["STREAM_CLIENT_CODEC"] == "hevc")
        precondition(sessionEnv["STREAM_CLIENT_HDR"] == "1")
        precondition(sessionEnv["STREAM_CLIENT_ADAPT"] == "0")
        precondition(sessionEnv["STREAM_CLIENT_MATCH_DISPLAY"] == "1")
        precondition(sessionEnv["STREAM_CLIENT_YUV444"] == "0")
        precondition(sessionEnv["STREAM_CLIENT_GAME_MODE"] == "1")
        precondition(sessionEnv["STREAM_CLIENT_AUDIO_FEC"] == "1")
        precondition(sessionEnv["STREAM_SESSION_MODE"] == "game")

        // PIN formatting and pairing events.
        precondition(Client.formatPIN("4829") == "4 8 2 9")
        client.update("pin 4829")
        precondition(client.stage == "pin" && !client.comparison.isHidden && client.comparison.stringValue == "4 8 2 9")
        client.update("paired")
        precondition(client.comparison.isHidden && client.stage == "paired")
        client.update("revoked")
        precondition(client.stage == "revoked")
        client.update("pin-wrong")
        precondition(client.stage == "pin-wrong")
        client.update("password-wrong")
        precondition(client.stage == "password-wrong")
        client.update("password-disabled")
        precondition(client.stage == "password-disabled")

        // Permanent saved devices persist across restart, update IP by cert fingerprint, and never save legacy guests.
        let certificate = String(repeating: "a", count: 64)
        client.guest.state = .off
        client.manual.state = .off
        client.changeMode()
        client.ip.stringValue = "100.64.10.42"
        client.unsaved = false
        client.update("peer-cert " + certificate)
        client.update("connected")
        precondition(client.savedDevices.devices.count == 1)
        precondition(client.savedDevices.devices[0].endpoint == "100.64.10.42:4343")
        precondition(client.savedDevices.devices[0].fingerprint == certificate)

        client.savedDevices.rename(endpoint: "100.64.10.42:4343", name: "PC Gamer")
        client.savedDevices.toggleFavorite(endpoint: "100.64.10.42:4343")
        let reloaded = SavedDeviceStore(defaults: testDefaults)
        precondition(reloaded.devices.count == 1 && reloaded.devices[0].name == "PC Gamer" && reloaded.devices[0].favorite)
        reloaded.remember(address: "192.168.1.50", fingerprint: certificate)
        precondition(reloaded.devices.count == 1 && reloaded.devices[0].endpoint == "192.168.1.50:4343")

        // Permanent-password pairing saves device permanently (guest checkbox is OFF).
        client.savedDevices = reloaded
        client.useHostPassword.state = .on
        client.ip.stringValue = "192.168.1.77"
        client.update("peer-cert " + String(repeating: "b", count: 64))
        client.update("connected")
        precondition(client.savedDevices.devices.count == 2)
        client.useHostPassword.state = .off

        // Legacy guest session never saves device.
        client.guest.state = .on
        client.selectGuest()
        client.ip.stringValue = "192.168.1.88"
        client.update("connected")
        precondition(client.savedDevices.devices.count == 2)

        client.forgetDevice(endpoint: "192.168.1.77:4343", purgeKeychain: false)
        precondition(client.savedDevices.devices.count == 1)

        print("OK Artemis launch args, PIN/password/revoked events, persistent settings, and saved devices")
    }
}
