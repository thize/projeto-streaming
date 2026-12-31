import Cocoa
import ServiceManagement

enum ClientTest {
    static func run(_ client: Client) {
        let suiteName = "local.stream.test.client.\(UUID().uuidString)"
        let testDefaults = UserDefaults(suiteName: suiteName)!
        defer { testDefaults.removePersistentDomain(forName: suiteName) }
        client.defaults = testDefaults
        client.savedDevices = SavedDeviceStore(defaults: testDefaults)

        for capture in [false, true] {
            for input in [false, true] {
                let state = HostPanel.PermissionStatus(capture: capture, input: input)
                let expected: PermissionGuide.Access? = !capture ? .screen : (input ? nil : .control)
                precondition(PermissionGuide.next(state) == expected)
            }
        }
        for bounds in [NSRect(x: -620, y: 70, width: 620, height: 500), NSRect(x: 176, y: 117, width: 821, height: 956)] {
            let guide = PermissionGuide.frame(bounds, drag: true)
            precondition(bounds.contains(guide) && guide.maxX == bounds.maxX - 16 && guide.minY == bounds.minY + 20)
        }
        precondition(!PermissionGuide.Access.network.draggable && !PermissionGuide.Access.mic.draggable)
        precondition(PermissionGuide.Access.screen.draggable && PermissionGuide.Access.control.draggable)
        // ResolutionCatalog unit checks (aspect ratios, scaling, Artemis bitrate formula, custom bounds).
        precondition(ResolutionCatalog.aspectRatioString(width: 1920, height: 1080) == "16:9")
        precondition(ResolutionCatalog.aspectRatioString(width: 3024, height: 1890) == "16:10")
        precondition(ResolutionCatalog.aspectRatioString(width: 3024, height: 1964) == "1.54:1")
        precondition(ResolutionCatalog.aspectRatioString(width: 2560, height: 1080) == "21:9")
        precondition(ResolutionCatalog.aspectRatioString(width: 3440, height: 1440) == "21:9")
        precondition(ResolutionCatalog.aspectRatioString(width: 5120, height: 1440) == "32:9")
        precondition(ResolutionCatalog.aspectRatioString(width: 1000, height: 1000) == "1:1")
        let scaled = ResolutionCatalog.scaledDimensions(width: 1920, height: 1080, scalePercent: 125)
        precondition(scaled.w == 2400 && scaled.h == 1350)
        precondition(ResolutionCatalog.recommendedBitrateKbps(width: 1920, height: 1080, fps: 60, yuv444: false) == 20_000)
        precondition(ResolutionCatalog.recommendedBitrateKbps(width: 1920, height: 1080, fps: 60, yuv444: true) == 30_000)
        precondition(ResolutionCatalog.recommendedBitrateKbps(width: 2560, height: 1440, fps: 60, yuv444: false) == 40_000)
        precondition(ResolutionCatalog.recommendedBitrateKbps(width: 3840, height: 2160, fps: 60, yuv444: false) == 80_000)
        precondition(ResolutionCatalog.clampCustomResolution(width: 320, height: 200) == nil)
        let clamped = ResolutionCatalog.clampCustomResolution(width: 2561, height: 1081)
        precondition(clamped?.w == 2560 && clamped?.h == 1080)

        let presets = ResolutionCatalog.buildPresets(
            clientNative: (3024, 1964, 120),
            clientSafeArea: (3024, 1890),
            customWidth: 2880,
            customHeight: 1800
        )
        precondition(presets.contains(where: { $0.key == "client_native" && $0.title.contains("3024×1964") && $0.title.contains("1.54:1") }))
        precondition(presets.contains(where: { $0.key == "client_safe" && $0.title.contains("sem notch") }))
        precondition(presets.contains(where: { $0.key == "custom" && $0.title.contains("2880×1800") }))
        let fpsList = ResolutionCatalog.fpsOptions(clientNativeHz: 120)
        precondition(fpsList.contains(where: { $0.value == 120 && $0.title.contains("nativo") }))

        // Launch arguments (no legacy manual/guest mode).
        client.useHostPassword.state = .off
        // StreamAddress accepts LAN, Tailscale, ULA, and public P2P IPv4/IPv6 while rejecting invalid scopes.
        let pubV4 = StreamAddress("203.0.113.42")
        precondition(pubV4?.endpoint == "203.0.113.42:4343" && pubV4?.isLocal == false && pubV4?.isV6 == false)
        let pubV6 = StreamAddress("2804:14d:5c60::10")
        precondition(pubV6?.endpoint == "[2804:14d:5c60::10]:4343" && pubV6?.isLocal == false && pubV6?.isV6 == true)
        let bracketV6 = StreamAddress("[2001:4860:4860::8888]")
        precondition(bracketV6?.endpoint == "[2001:4860:4860::8888]:4343" && bracketV6?.isLocal == false)
        precondition(StreamAddress("192.168.1.50")?.isLocal == true)
        precondition(StreamAddress("100.110.60.42")?.isLocal == true)
        precondition(StreamAddress("fd7a:115c:a1e0::1")?.isLocal == true)
        for invalid in ["", "0.0.0.0", "255.255.255.255", "224.0.0.1", "169.254.1.1", "::", "fe80::1", "ff02::1", "::ffff:127.0.0.1", "example.org"] {
            precondition(StreamAddress(invalid) == nil, "Expected nil for \(invalid)")
        }
        let artemisArgs = client.launchArguments(endpoint: "192.168.1.50:4343", record: "pc-192-168-1-50")
        precondition(artemisArgs.prefix(2) == ["connect-artemis", "192.168.1.50:4343"])

        let discoveredPwArgs = client.launchArguments(endpoint: "100.110.60.42:4343", record: "pc-100-110-60-42", usePassword: true)
        precondition(discoveredPwArgs.prefix(2) == ["connect-password", "100.110.60.42:4343"])
        precondition(client.useHostPassword.state == .off)

        client.useHostPassword.state = .on
        let pwArgs = client.launchArguments(endpoint: "192.168.1.50:4343", record: "pc-192-168-1-50")
        precondition(pwArgs.prefix(2) == ["connect-password", "192.168.1.50:4343"])
        client.useHostPassword.state = .off

        // Host password sanitization.
        precondition(Client.sanitizedHostPassword("") == nil)
        precondition(Client.sanitizedHostPassword("   ") == nil)
        precondition(Client.sanitizedHostPassword("abc") == nil)
        precondition(Client.sanitizedHostPassword("ab\ncd") == nil)
        precondition(Client.sanitizedHostPassword(String(repeating: "a", count: 129)) == nil)
        precondition(Client.sanitizedHostPassword("  senha123  ") == "senha123")
        precondition(Client.sanitizedHostPassword("minha senha 2026") == "minha senha 2026")

        // Nearby info parsing and discovered-host password button layout.
        client.applyNearbyInfoLines([
            "100.110.60.42\tDESKTOP-UBL9KTP\t1\t0\t1\ttailscale",
            "192.168.1.55\tPC-SEM-SENHA\t0\t0\t0\tlan",
            "100.110.60.99\t\t1\t0\t0\ttailscale"
        ])
        precondition(client.discoveredHostHasPassword("100.110.60.42"))
        precondition(client.discoveredViaTailscale["100.110.60.42"] == true)
        precondition(client.discoveredNames["100.110.60.42"] == "DESKTOP-UBL9KTP")
        precondition(!client.discoveredHostHasPassword("192.168.1.55"))
        precondition(client.discoveredViaTailscale["192.168.1.55"] == false)
        precondition(client.discoveredNames["192.168.1.55"] == "PC-SEM-SENHA")
        precondition(client.discoveredHostHasPassword("100.110.60.99"))
        precondition(client.discoveredViaTailscale["100.110.60.99"] == true)

        let pwRow = client.makeDiscoveredHostRowViews(host: "100.110.60.42", index: 0, x: 18, y: 16, width: 592)
        let pwButtons = pwRow.views.compactMap { $0 as? NSButton }
        let pwLabels = pwRow.views.compactMap { $0 as? NSTextField }
        guard let pwBtn = pwButtons.first(where: { $0.title == "Entrar com senha" && $0.identifier?.rawValue == "discovered.password.100.110.60.42" }),
              let pairBtn = pwButtons.first(where: { $0.title == "Parear com PIN" && $0.identifier?.rawValue == "discovered.pair.100.110.60.42" }) else {
            preconditionFailure("Expected both password and pair buttons for host with password")
        }
        precondition(pwBtn.frame.maxX < pairBtn.frame.minX)
        precondition(pwLabels.allSatisfy { $0.frame.maxX < pwBtn.frame.minX })
        precondition(pwLabels.contains { $0.stringValue == "Tailscale" })
        precondition(pwLabels.contains { $0.stringValue == "Senha disponível" })

        let noPwRow = client.makeDiscoveredHostRowViews(host: "192.168.1.55", index: 1, x: 18, y: 78, width: 592)
        let noPwButtons = noPwRow.views.compactMap { $0 as? NSButton }
        let noPwLabels = noPwRow.views.compactMap { $0 as? NSTextField }
        precondition(!noPwButtons.contains { $0.title == "Entrar com senha" })
        precondition(noPwButtons.contains { $0.title == "Parear com PIN" && $0.identifier?.rawValue == "discovered.pair.192.168.1.55" })
        precondition(!noPwLabels.contains { $0.stringValue.contains("Senha disponível") })

        client.applyNearbyInfoLines([
            "100.110.60.42\tDESKTOP-UBL9KTP\t0\t0\t1\ttailscale"
        ])
        precondition(!client.discoveredHostHasPassword("100.110.60.42"))

        // Persistent settings, display targets, scaling, unified webcam & mode switching.
        client.accessibilityGranted = { true }
        client.loadPersistedClientSettings()
        checkProfiles(client)
        // The rest edits every setting, so it runs in a profile of the person.
        client.profiles.choose("auto")
        client.profiles.create("Teste")
        client.loadPersistedClientSettings()
        client.yuv444Option.state = .off
        precondition(client.selectedMouseMode() == "auto")
        let desktopEnv = client.sessionEnvironment()
        precondition(desktopEnv["STREAM_CLIENT_YUV444"] == "0")
        precondition(desktopEnv["STREAM_CLIENT_GAME_MODE"] == "0")
        precondition(desktopEnv["STREAM_CLIENT_VIRTUAL_DISPLAY"] == "0")
        precondition(desktopEnv["STREAM_SESSION_MODE"] == "desktop")
        precondition(desktopEnv["STREAM_CAPTURE_SYS_KEYS"] == "fullscreen")
        // Explicit user opt-in enables YUV 4:4:4.
        client.yuv444Option.state = .on
        precondition(client.sessionEnvironment()["STREAM_CLIENT_YUV444"] == "1")

        // AV1 hardware decode capability check & Debug logs env propagation.
        client.codecPopup.selectItem(at: 0) // auto
        client.av1HardwareDecodeSupported = { false }
        precondition(!(client.sessionEnvironment()["STREAM_ACCEPT"] ?? "").contains("av1"))
        client.av1HardwareDecodeSupported = { true }
        precondition((client.sessionEnvironment()["STREAM_ACCEPT"] ?? "").contains("av1"))
        client.codecPopup.selectItem(at: 3) // explicit av1 (allows software fallback)
        client.av1HardwareDecodeSupported = { false }
        precondition((client.sessionEnvironment()["STREAM_ACCEPT"] ?? "").contains("av1"))
        client.codecPopup.selectItem(at: 0)

        precondition(client.sessionEnvironment()["STREAM_DEBUG_LOG"] == nil)
        client.debugLogsOption.state = .on
        client.savePersistedClientSettings()
        precondition(client.sessionEnvironment()["STREAM_DEBUG_LOG"] == "1")
        client.debugLogsOption.state = .off
        client.savePersistedClientSettings()
        precondition(client.sessionEnvironment()["STREAM_DEBUG_LOG"] == nil)

        // Switch to virtual display + custom resolution + scale + OBS webcam + fullscreen + 5.1 audio + frame pacing.
        client.displayTargetControl.selectedSegment = 2 // virtual
        client.windowModeControl.selectedSegment = 1 // fullscreen
        client.framePacingOption.state = .on
        client.audioChannelsPopup.selectItem(at: 1) // 5.1
        client.webcamPopup.selectItem(at: 1) // obs
        client.codecPopup.selectItem(at: 2) // hevc
        client.hdrOption.state = .on
        client.scaleSlider.doubleValue = 100
        if let idx1440 = client.resolutionOptions.firstIndex(where: { $0.key == "1440p" }) {
            client.resolutionPopup.selectItem(at: idx1440)
        }
        client.fpsPopup.selectItem(at: 3) // 120 fps
        client.autoBitrateOption.state = .on
        client.shortcutCaptureControl.selectedSegment = 2 // always
        client.sessionModeControl.selectedSegment = 1
        client.yuv444Option.state = .off
        client.savePersistedClientSettings()

        precondition(client.sessionEnvironment()["STREAM_MOUSE_RAW"] == "0")
        client.rawMouseOption.state = .on
        client.savePersistedClientSettings()
        client.rawMouseOption.state = .off
        client.loadPersistedClientSettings()
        precondition(client.sessionEnvironment()["STREAM_MOUSE_RAW"] == "1")
        client.rawMouseOption.state = .off
        client.savePersistedClientSettings()

        precondition(client.sessionEnvironment()["STREAM_CMD_AS_CTRL"] == "0")
        client.commandAsControlOption.state = .on
        client.savePersistedClientSettings()
        client.commandAsControlOption.state = .off
        client.loadPersistedClientSettings()
        precondition(client.sessionEnvironment()["STREAM_CMD_AS_CTRL"] == "1")
        client.syncNumericControls()
        precondition(client.macShortcutsOption.isEnabled)
        client.commandAsControlOption.state = .off
        client.savePersistedClientSettings()
        client.syncNumericControls()
        precondition(!client.macShortcutsOption.isEnabled)

        // The text shortcuts are on until someone turns them off.
        client.profiles.choose("auto")
        client.defaults.removeObject(forKey: "client.macShortcuts")
        client.macShortcutsOption.state = .off
        client.loadPersistedClientSettings()
        precondition(client.sessionEnvironment()["STREAM_MAC_SHORTCUTS"] == "1")
        client.macShortcutsOption.state = .off
        client.savePersistedClientSettings()
        client.macShortcutsOption.state = .on
        client.loadPersistedClientSettings()
        precondition(client.sessionEnvironment()["STREAM_MAC_SHORTCUTS"] == "0")
        client.macShortcutsOption.state = .on
        client.savePersistedClientSettings()
        client.profiles.choose(client.profiles.custom[0].id)
        client.loadPersistedClientSettings()

        // A manual bitrate is a ceiling unless the fixed rate was asked for.
        assert(client.sessionEnvironment()["STREAM_CLIENT_ADAPT"] == "1")
        client.applyBitrate(mbps: 40)
        assert(client.sessionEnvironment()["STREAM_CLIENT_ADAPT"] == "1")
        assert(client.sessionEnvironment()["STREAM_CLIENT_KBPS"] == "40000")
        client.fixedRateOption.state = .on
        client.savePersistedClientSettings()
        assert(client.sessionEnvironment()["STREAM_CLIENT_ADAPT"] == "0")
        assert(client.profiles.bool(forKey: "client.fixedRate") && !client.defaults.bool(forKey: "client.fixedRate"))
        client.autoBitrateOption.state = .on
        assert(client.sessionEnvironment()["STREAM_CLIENT_ADAPT"] == "1")
        client.fixedRateOption.state = .off
        client.savePersistedClientSettings()

        let vEnv = client.sessionEnvironment()
        precondition(vEnv["STREAM_CLIENT_VIRTUAL_DISPLAY"] == "1")
        precondition(vEnv["STREAM_CLIENT_ONLY_VIRTUAL"] == "0" && vEnv["STREAM_CLIENT_MUTE_HOST"] == "0")
        precondition(vEnv["STREAM_CLIENT_MATCH_DISPLAY"] == "0")
        precondition(vEnv["STREAM_FULLSCREEN"] == "1")
        precondition(vEnv["STREAM_FRAME_PACING"] == "1")
        precondition(vEnv["STREAM_SURROUND"] == "1")
        precondition(vEnv["STREAM_CAMERA_APPS"] == "1")
        precondition(vEnv["STREAM_PREVIEW"] == "0")
        precondition(vEnv["STREAM_CLIENT_WIDTH"] == "2560")
        precondition(vEnv["STREAM_CLIENT_HEIGHT"] == "1440")
        precondition(vEnv["STREAM_CLIENT_FPS"] == "120")
        precondition(vEnv["STREAM_CLIENT_CODEC"] == "hevc")
        precondition(vEnv["STREAM_CLIENT_HDR"] == "1")
        precondition(vEnv["STREAM_CLIENT_YUV444"] == "0")
        precondition(vEnv["STREAM_CLIENT_GAME_MODE"] == "1")
        precondition(vEnv["STREAM_MOUSE"] == "auto") // the session mode leaves it alone
        for mode in ["relative", "absolute", "auto"] {
            client.mouseModeControl.selectedSegment = Client.mouseModes.firstIndex(of: mode)!
            client.savePersistedClientSettings()
            client.mouseModeControl.selectedSegment = 1
            client.defaults.set("relative", forKey: "client.mouseMode") // left by an older version
            client.loadPersistedClientSettings()
            precondition(client.sessionEnvironment()["STREAM_MOUSE"] == mode)
        }
        precondition(vEnv["STREAM_CAPTURE_SYS_KEYS"] == "always")
        client.loadPersistedClientSettings()
        precondition(client.selectedShortcutCaptureKey() == "always")
        client.shortcutCaptureControl.selectedSegment = 0 // never
        precondition(client.sessionEnvironment()["STREAM_CAPTURE_SYS_KEYS"] == "never")
        precondition(client.clientVideoSummary().contains("Monitor Virtual"))
        precondition(client.clientVideoSummary().contains("2560×1440 (16:9)"))

        // Switch webcam to preview -> mutually exclusive by construction (1 single control!).
        client.webcamPopup.selectItem(at: 2)
        let pEnv = client.sessionEnvironment()
        precondition(pEnv["STREAM_CAMERA_APPS"] == "0" && pEnv["STREAM_PREVIEW"] == "1")

        // Switch display target to host_match.
        client.displayTargetControl.selectedSegment = 1
        let mEnv = client.sessionEnvironment()
        precondition(mEnv["STREAM_CLIENT_VIRTUAL_DISPLAY"] == "0" && mEnv["STREAM_CLIENT_MATCH_DISPLAY"] == "1")

        // PIN & status events.
        let scanned = Date()
        precondition(Client.scanDue(last: nil, now: scanned, visible: false))
        precondition(!Client.scanDue(last: scanned, now: scanned + 4, visible: true))
        precondition(Client.scanDue(last: scanned, now: scanned + 5, visible: true))
        precondition(!Client.scanDue(last: scanned, now: scanned + 59, visible: false))
        precondition(Client.scanDue(last: scanned, now: scanned + 60, visible: false))

        for host in ["100.64.0.1", "100.127.255.254", "fd7a:115c:a1e0::1"] {
            precondition(StreamAddress(host)?.isTailscale == true)
        }
        for host in ["100.63.0.1", "100.128.0.1", "192.168.1.2", "fd7a:115c:a1e1::1"] {
            precondition(StreamAddress(host)?.isTailscale == false)
        }

        precondition(Client.formatPIN("4829") == "4 8 2 9")
        client.update("pin 4829")
        precondition(client.stage == "pin" && !client.comparison.isHidden && client.comparison.stringValue == "4 8 2 9")
        client.update("paired")
        precondition(client.comparison.isHidden && client.stage == "paired")
        client.update("revoked")
        precondition(client.stage == "revoked")

        // Saved devices persistence and probe state updates.
        let certificate = String(repeating: "a", count: 64)
        client.ip.stringValue = "100.64.10.42"
        client.unsaved = false
        client.update("peer-cert " + certificate)
        client.update("connected")
        precondition(client.savedDevices.devices.count == 1)
        precondition(client.savedDevices.devices[0].endpoint == "100.64.10.42:4343")
        client.update("host-card 02:ab:00:01:02:03")
        client.update("connected")
        precondition(SavedDeviceStore(defaults: testDefaults).devices[0].mac == "02:ab:00:01:02:03")
        client.deviceStatuses["100.64.10.42:4343"] = HostProbeState(
            endpoint: "100.64.10.42:4343",
            online: true,
            busy: false,
            name: "PC Gamer",
            has_password: true,
            virtual_display: true,
            rtt_ms: 4
        )
        client.savedDevices.rename(endpoint: "100.64.10.42:4343", name: "PC Gamer")
        client.savedDevices.toggleFavorite(endpoint: "100.64.10.42:4343")
        let reloaded = SavedDeviceStore(defaults: testDefaults)
        precondition(reloaded.devices.count == 1 && reloaded.devices[0].name == "PC Gamer" && reloaded.devices[0].favorite)
        client.forgetDevice(endpoint: "100.64.10.42:4343", purgeKeychain: false)
        precondition(client.savedDevices.devices.isEmpty)

        // Structured errors, warnings, progress stages, and HostInfo.missing_permissions decoding.
        let jsonWithPerms = """
        {"endpoint":"192.168.1.77:4343","online":true,"busy":false,"name":"MacMini","has_password":false,"virtual_display":true,"rtt_ms":3,"missing_permissions":["screen_recording","accessibility"]}
        """.data(using: .utf8)!
        let decodedWithPerms = try! JSONDecoder().decode(HostProbeState.self, from: jsonWithPerms)
        precondition(decodedWithPerms.missing_permissions == ["screen_recording", "accessibility"])
        let jsonLegacy = """
        {"endpoint":"192.168.1.78:4343","online":true,"busy":false,"name":"OldHost","has_password":false,"virtual_display":false,"rtt_ms":5}
        """.data(using: .utf8)!
        let decodedLegacy = try! JSONDecoder().decode(HostProbeState.self, from: jsonLegacy)
        precondition(decodedLegacy.missing_permissions == nil)

        client.applyNearbyInfoLines([
            "192.168.1.77\tMacMini\t0\t0\t1\tlan\tscreen_recording,accessibility"
        ])
        precondition(client.missingPermissions(forHost: "192.168.1.77") == ["screen_recording", "accessibility"])
        let warnRow = client.makeDiscoveredHostRowViews(host: "192.168.1.77", index: 0, x: 18, y: 16, width: 592)
        let warnLabels = warnRow.views.compactMap { $0 as? NSTextField }
        precondition(warnLabels.contains { $0.stringValue.contains("Permissão pendente") })

        for stage in ["looking", "connecting", "auth", "authenticated", "negotiating", "waiting-video"] {
            client.finish(true)
            client.stage = stage
            client.lastErrorLine = "Error: stream finished early (0 bytes read)"
            client.finish(false)
            precondition(client.activeFeedback?.title == "Erro não catalogado")
            precondition(client.lastErrorSummary.contains(stage) && client.lastErrorSummary.contains("stream finished early"))
            precondition(client.activeFeedback?.primaryAction == .retry)
        }
        client.update("error future-code detalhe original")
        precondition(client.activeFeedback?.title == "Erro não catalogado")
        precondition(client.lastErrorSummary.contains("future-code") && client.lastErrorSummary.contains("detalhe original"))
        client.update("error protocol-version-mismatch QUIC")
        precondition(client.activeFeedback?.title.contains("incompatíveis") == true)
        client.finish(true)
        client.lastErrorLine = ""
        client.update("waiting-video")
        client.update("mic-denied")
        precondition(client.stage == "waiting-video" && Client.connectionStageInfo(for: "waiting-video").step == 5)
        client.update("video-ready")
        precondition(client.stage == "video-ready")
        client.update("reconnecting")
        precondition(client.stage == "video-ready" && client.lastStatusMessage.contains("Reconectando"))
        client.update("reconnected")
        precondition(client.stage == "video-ready" && client.lastStatusMessage.hasPrefix("Conectado a "))
        precondition(Client.feedbackForErrorCode("host-closed", humanMessage: "", hostIP: "h").kind == .warning)
        precondition(Client.feedbackForErrorCode("session-replaced", humanMessage: "", hostIP: "h").kind == .warning)

        client.update("warning host-missing-accessibility Host sem Acessibilidade")
        precondition(client.activeWarning?.code == "host-missing-accessibility")
        precondition(client.activeWarning?.title.contains("somente visualização") == true)

        client.update("error host-missing-screen-recording Screen Recording missing on host")
        precondition(client.activeFeedback?.code == "host-missing-screen-recording")
        precondition(client.activeFeedback?.title.contains("Gravação de Tela") == true)
        precondition(client.activeFeedback?.primaryAction == .retry)
        precondition(client.activeFeedback?.secondaryAction == .openLogs)

        var openedClientURLs: [URL] = []
        client.openSettingsURL = { url in openedClientURLs.append(url); return true }
        client.update("error local-network-denied EPERM sending UDP")
        precondition(client.activeFeedback?.code == "local-network-denied")
        precondition(client.activeFeedback?.primaryAction == .openLocalNetworkSettings)
        client.openLocalNetworkSettings()
        precondition(openedClientURLs == [HostPanel.localNetworkSettingsURL])

        client.codecPopup.selectItem(at: 2) // hevc
        client.yuv444Option.state = .on
        client.hdrOption.state = .on
        client.update("error video-timeout 0 frames received in 8s")
        precondition(client.activeFeedback?.code == "video-timeout")
        precondition(client.activeFeedback?.primaryAction == .fallbackH264)
        client.ip.stringValue = ""
        client.fallbackToH264()
        precondition(client.sessionEnvironment()["STREAM_CLIENT_CODEC"] == "h264")
        precondition(client.yuv444Option.state == .off && client.hdrOption.state == .off)

        // The next session opens as the last one ended. A session that never opened the player, or that
        // did not change it, leaves the choice of the person alone.
        for (opened, last) in [(false, true), (true, false)] {
            client.windowModeControl.selectedSegment = opened ? 1 : 0
            client.savePersistedClientSettings()
            client.openedFullscreen = opened
            testDefaults.set(last, forKey: "player.fullscreen")
            client.finish(true)
            precondition(client.windowModeControl.selectedSegment == (last ? 1 : 0))
            precondition(client.profiles.string(forKey: "client.windowMode") == (last ? "fullscreen" : "windowed"))
            precondition(client.profiles.bool(forKey: "client.fullscreen") == last)
            precondition(client.sessionEnvironment()["STREAM_FULLSCREEN"] == (last ? "1" : "0"))
            client.windowModeControl.selectedSegment = opened ? 1 : 0
            client.finish(true)
            client.openedFullscreen = last
            client.finish(true)
            precondition(client.windowModeControl.selectedSegment == (opened ? 1 : 0))
        }

        // Never drop lastErrorLine when failing after "connected"!
        client.ip.stringValue = "100.64.10.42"
        client.unsaved = false
        client.nearbyEndpoint = "100.64.10.42:4343"
        client.update("peer-cert " + certificate)
        client.update("connected")
        client.detail.stringValue = ""
        client.lastErrorLine = "Error: VideoToolbox decode session invalidated (-12909)"
        client.finish(false)
        precondition(client.activeFeedback?.technicalDetail == "Error: VideoToolbox decode session invalidated (-12909)")
        precondition(client.detail.stringValue == "Error: VideoToolbox decode session invalidated (-12909)")
        client.forgetDevice(endpoint: "100.64.10.42:4343", purgeKeychain: false)

        // rebuildClientHome() MUST NOT steal focus while typing in IP or password fields.
        client.mountHomeUIForTesting()
        let ipSuperviewBefore = client.ip.superview
        precondition(ipSuperviewBefore != nil)
        precondition(client.window.makeFirstResponder(client.ip))
        let responderBefore = client.window.firstResponder
        client.rebuildClientHome()
        precondition(client.ip.superview === ipSuperviewBefore)
        precondition(client.window.firstResponder === responderBefore)

        // Logs: nível/origem do registro e ciclo de ordenação (asc, desc, padrão).
        let parsed = LogReader.parse("""
        [2026-01-02T10:00:00.000Z] [client] starting connection
        [2026-01-02T10:00:01.000Z] [host-stderr] permission-missing accessibility
        [2026-01-02T10:00:02.000Z] [client] error connect-failed timeout
        """)
        precondition(parsed.map(\.source) == ["Cliente", "Host", "Cliente"])
        precondition(parsed.map(\.level) == [.info, .warn, .error])
        precondition(parsed[0].date != nil)
        precondition(LogSort.apply(nil, to: parsed).map(\.order) == [2, 1, 0])
        let first = LogSort.next(nil, .level)
        let second = LogSort.next(first, .level)
        precondition(first?.ascending == true && second?.ascending == false && LogSort.next(second, .level) == nil)
        precondition(LogSort.apply(first, to: parsed).map(\.level) == [.error, .warn, .info])
        precondition(LogSort.apply(second, to: parsed).map(\.level) == [.info, .warn, .error])
        precondition(LogSort(stored: first?.stored) == first && LogSort(stored: "nada") == nil)

        // Busca sem acento nem caixa.
        let sample = [PaletteItem(group: "Permissões", title: "Gravação de Tela", symbol: "lock", run: {})]
        precondition(CommandPalette.matching(sample, "gravacao TELA").count == 1)
        precondition(CommandPalette.matching(sample, "microfone").isEmpty)

        // A lost microphone and its return are both told in the session notes.
        precondition(client.devices("mic-unavailable") && client.devices("mic-back"))
        precondition(client.notes.last == "Microfone de volta")

        checkProfileCard(client)
        checkClipboard(client)
        checkMenuBar()

        // Session log redaction check.
        let redacted = StreamLogStore.redact("pin 4829 password=supersecret")
        precondition(!redacted.contains("4829") && !redacted.contains("supersecret"))

        print("OK ResolutionCatalog, quick profiles, virtual display, unified webcam, Artemis bitrate, persistent settings, PIN events, saved devices, structured errors, focus preservation, clipboard, menu bar, and log redaction")
    }

    private static func checkMenuBar() {
        let launch = NSAppleEventDescriptor(eventClass: kCoreEventClass, eventID: kAEOpenApplication,
                                            targetDescriptor: nil, returnID: AEReturnID(kAutoGenerateReturnID),
                                            transactionID: AETransactionID(kAnyTransactionID))
        precondition(!Client.isLoginLaunch(nil) && !Client.isLoginLaunch(launch))
        launch.setParam(NSAppleEventDescriptor(enumCode: keyAELaunchedAsLogInItem), forKeyword: keyAEPropData)
        precondition(Client.isLoginLaunch(launch))

        // Only mount the menu and window. Do not start discovery or listen for remote sessions.
        let client = Client()
        var loginStatus = SMAppService.Status.notRegistered
        var changes = [Bool]()
        var settingsOpened = 0
        var errors = 0
        client.loginStatus = { loginStatus }
        client.setLoginEnabled = { enabled in
            changes.append(enabled)
            loginStatus = enabled ? .enabled : .notRegistered
        }
        client.openLoginSettings = { settingsOpened += 1 }
        client.reportLoginError = { _ in errors += 1 }
        client.window.animationBehavior = .none
        client.installStatusItem()
        guard let item = client.statusItem, let menu = item.menu else { preconditionFailure("Missing Stream menu") }
        client.installStatusItem()
        precondition(client.statusItem === item)
        precondition(item.button?.image?.isTemplate == true)
        precondition(!client.window.isReleasedWhenClosed)
        precondition(!client.applicationShouldTerminateAfterLastWindowClosed(NSApp))
        precondition(menu.items.filter { !$0.isSeparatorItem }.map(\.title) ==
                     ["Abrir Stream", "Configurações…", "Permissões deste Mac…", "Iniciar com o macOS", "Sair do Stream"])
        precondition(menu.items.last?.action == #selector(NSApplication.terminate(_:)))
        precondition(menu.items.last?.target === NSApp)

        let loginIndex = menu.indexOfItem(withTitle: "Iniciar com o macOS")
        let login = menu.items[loginIndex]
        precondition(login.state == .off && changes.isEmpty)
        menu.performActionForItem(at: loginIndex)
        precondition(login.state == .on && changes == [true])
        menu.performActionForItem(at: loginIndex)
        precondition(login.state == .off && changes == [true, false])
        loginStatus = .requiresApproval
        menu.delegate?.menuNeedsUpdate?(menu)
        precondition(login.state == .mixed && login.title.contains("Ajustes"))
        menu.performActionForItem(at: loginIndex)
        precondition(settingsOpened == 1 && changes == [true, false] && errors == 0)
        loginStatus = .enabled
        menu.delegate?.menuNeedsUpdate?(menu)
        precondition(login.state == .on && login.title == "Iniciar com o macOS")
        client.setLoginEnabled = { _ in throw NSError(domain: "LoginTest", code: 1) }
        menu.performActionForItem(at: loginIndex)
        precondition(login.state == .on && errors == 1)

        menu.performActionForItem(at: 0)
        precondition(client.window.isVisible && client.section == .client)
        client.window.performClose(nil)
        precondition(!client.window.isVisible && client.statusItem === item)
        menu.performActionForItem(at: 1)
        precondition(client.window.isVisible && client.section == .settings)
        client.window.performClose(nil)
        precondition(!client.applicationShouldHandleReopen(NSApp, hasVisibleWindows: false))
        precondition(client.window.isVisible && client.section == .settings && client.statusItem === item)
        client.hostPanel.permissionProvider = { (false, false) }
        menu.performActionForItem(at: 2)
        guard let sheet = client.window.attachedSheet else { preconditionFailure("Missing permission sheet") }
        precondition(sheet.title == "Permissões deste Mac")
        let steps = sheet.contentView!.subviews.flatMap { $0.subviews }.compactMap { $0 as? Btn }
        precondition(steps.map { $0.isEnabled } == [true, false])
        var visited: URL?
        client.hostPanel.openSettingsURL = { visited = $0; return true }
        steps[0].performClick(nil)
        precondition(visited == HostPanel.screenCaptureSettingsURL)
        let close = sheet.contentView!.subviews.compactMap { $0 as? Btn }.first { $0.title == "Agora não" }
        close?.performClick(nil)
        precondition(client.window.attachedSheet == nil)
        client.hostPanel.permissionProvider = { (true, false) }
        client.openPermissionSettings()
        guard let second = client.window.attachedSheet else { preconditionFailure("Missing control step") }
        let rows = second.contentView!.subviews.flatMap { $0.subviews }.compactMap { $0 as? Btn }
        precondition(rows.map { $0.isEnabled } == [false, true])
        rows[1].performClick(nil)
        precondition(visited == HostPanel.accessibilitySettingsURL)
        client.hostPanel.permissionProvider = { (true, true) }
        let deadline = Date().addingTimeInterval(3)
        while client.window.attachedSheet != nil && Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        }
        precondition(client.window.attachedSheet == nil)
        client.openPermissionSettings()
        precondition(client.window.attachedSheet == nil)
        client.window.close()
        client.applicationWillTerminate(Notification(name: NSApplication.willTerminateNotification))
        precondition(client.statusItem == nil)
    }

    /// Copy and paste between the computers, on a pasteboard of its own.
    // What a ready profile promises reaches the player and cannot be edited; a custom one keeps everything.
    private static func checkProfiles(_ client: Client) {
        func sent() -> [String?] {
            let env = client.sessionEnvironment()
            return ["STREAM_PROFILE", "STREAM_SESSION_MODE", "STREAM_CLIENT_GAME_MODE", "STREAM_CLIENT_YUV444", "STREAM_MOUSE",
                    "STREAM_VSYNC", "STREAM_CLIENT_CODEC"].map { env[$0] }
        }
        let work = ["Trabalho / Desktop", "desktop", "0", "1", "absolute", "0", "auto"]
        precondition(client.profiles.activeID == "auto")
        precondition(sent() == ["Automático", "desktop", "0", "1", "auto", "0", "auto"])
        client.chooseProfile("desktop")
        precondition(sent() == work)
        client.syncNumericControls()
        for control in [client.yuv444Option, client.codecPopup, client.vsyncOption] as [NSControl] { precondition(!control.isEnabled) }
        precondition(!client.mouseModeControl.isEnabled && !client.sessionModeControl.isEnabled && client.hdrOption.isEnabled)

        // Even a control moved by code leaves a ready profile as it was; the rest is general.
        client.yuv444Option.state = .off
        client.mouseModeControl.selectedSegment = 2
        client.framePacingOption.state = .on
        client.applyFps(120)
        client.chooseProfile("game")
        precondition(sent() == ["Jogos", "game", "1", "0", "relative", "0", "auto"])
        precondition(client.framePacingOption.state == .on && client.selectedFps() == 120)
        client.syncNumericControls()
        precondition(client.codecPopup.isEnabled && !client.yuv444Option.isEnabled)
        client.codecPopup.selectItem(at: 1)
        client.optionChanged()
        client.chooseProfile("desktop")
        precondition(sent() == work)
        client.chooseProfile("game")
        precondition(client.sessionEnvironment()["STREAM_CLIENT_CODEC"] == "h264")
        client.codecPopup.selectItem(at: 0)
        client.optionChanged()

        // A custom profile starts as a copy, takes every change and gives none to the others.
        client.chooseProfile("desktop")
        let notebook = client.profiles.create("Notebook")
        client.loadPersistedClientSettings()
        precondition(sent() == ["Notebook"] + work.dropFirst())
        client.syncNumericControls()
        precondition(client.yuv444Option.isEnabled && client.mouseModeControl.isEnabled && client.codecPopup.isEnabled)
        client.mouseModeControl.selectedSegment = 2
        client.sessionModeControl.selectedSegment = 1
        client.vsyncOption.state = .on
        client.framePacingOption.state = .off
        client.overlayOption.state = .on
        client.applyFps(30)
        client.chooseProfile("desktop")
        precondition(sent() == work && client.selectedFps() == 120)
        precondition(client.framePacingOption.state == .on && client.overlayOption.state == .on) // the overlay is general
        client.chooseProfile(notebook)
        precondition(sent() == ["Notebook", "game", "1", "1", "relative", "1", "auto"] && client.selectedFps() == 30)

        // Another start of the app finds the same profiles.
        let again = ProfileStore(defaults: client.defaults)
        precondition(again.activeID == notebook && again.activeTitle == "Notebook" && again.integer(forKey: "client.fps") == 30)

        // Names never repeat, not even the ones of the ready profiles.
        client.profiles.create("  notebook ")
        precondition(client.profiles.activeTitle == "notebook 2")
        client.profiles.rename(client.profiles.activeID, "Jogos")
        precondition(client.profiles.activeTitle == "Jogos 2")
        client.profiles.rename(client.profiles.activeID, "Jogos 2")
        precondition(client.profiles.activeTitle == "Jogos 2")
        client.profiles.rename("game", "Outro")
        precondition(client.profiles.title("game") == "Jogos")
        client.removeProfile(client.profiles.activeID)
        precondition(client.profiles.activeID == "auto" && client.profiles.custom.map(\.name) == ["Notebook"])
        client.removeProfile("game")
        precondition(client.profiles.exists("game"))

        // H.264 has no room in a profile with the codec fixed: it goes to one of the person, always the same.
        client.chooseProfile("desktop")
        client.fallbackToH264()
        precondition(sent() == ["Compatível (H.264)", "desktop", "0", "0", "absolute", "0", "h264"])
        client.chooseProfile("desktop")
        precondition(sent() == work)
        client.fallbackToH264()
        precondition(client.profiles.custom.count == 2 && client.sessionEnvironment()["STREAM_CLIENT_CODEC"] == "h264")

        // The window left by a session belongs to the profile it was opened with.
        client.chooseProfile("desktop")
        client.windowModeControl.selectedSegment = 0
        client.optionChanged()
        for (opened, kept) in [("desktop", 1), ("game", 0)] {
            client.windowModeControl.selectedSegment = 0
            client.optionChanged()
            client.openedFullscreen = false
            client.sessionProfile = opened
            client.defaults.set(true, forKey: "player.fullscreen")
            client.keepWindowMode()
            precondition(client.windowModeControl.selectedSegment == kept)
        }
        client.optionChanged()
        client.sessionProfile = nil

        checkOlderSettings()
        for profile in client.profiles.custom { client.removeProfile(profile.id) }
        client.applyFps(60)
        client.framePacingOption.state = .off
        client.overlayOption.state = .off
        client.optionChanged()
    }

    // Settings saved before the profiles existed keep doing the same thing.
    private static func checkOlderSettings() {
        let cases: [([String: Any], String, [String: String])] = [
            ([:], "Automático", [:]),
            (["client.sessionMode": "desktop", "client.yuv444": false, "client.pointerMode": "auto", "client.codec": "auto"], "Automático", [:]),
            (["client.sessionMode": "game", "client.yuv444": false, "client.pointerMode": "auto", "client.framePacing": true], "Jogos", [:]),
            (["client.sessionMode": "desktop", "client.yuv444": true, "client.pointerMode": "absolute"], "Trabalho / Desktop", [:]),
            (["client.sessionMode": "desktop", "client.yuv444": true, "client.pointerMode": "auto"], "Automático", [:]),
            (["client.sessionMode": "game", "client.yuv444": true, "client.pointerMode": "auto"], "Meus ajustes",
             ["client.sessionMode": "game", "client.pointerMode": "auto"]),
            (["client.sessionMode": "desktop", "client.codec": "h264"], "Meus ajustes", ["client.codec": "h264"])
        ]
        for (stored, title, kept) in cases {
            let suite = "local.stream.test.profiles.\(UUID().uuidString)"
            let defaults = UserDefaults(suiteName: suite)!
            defer { defaults.removePersistentDomain(forName: suite) }
            stored.forEach { defaults.set($0.value, forKey: $0.key) }
            let store = ProfileStore(defaults: defaults)
            precondition(store.activeTitle == title, "\(stored) -> \(store.activeTitle)")
            for (key, value) in kept { precondition(store.string(forKey: key) == value) }
            precondition(ProfileStore(defaults: defaults).activeTitle == title)
        }
        // A list someone broke by hand does not take the app down.
        let suite = "local.stream.test.profiles.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set([["id": "game", "name": "Falso"], ["name": "Sem id"], "texto", ["id": "a", "name": "\n"]] as [Any], forKey: ProfileStore.listKey)
        defaults.set("sumiu", forKey: ProfileStore.activeKey)
        let store = ProfileStore(defaults: defaults)
        precondition(store.activeID == "auto" && store.custom.map(\.name) == ["Meu perfil"])
    }

    // The card lists every profile, marks the one in use and keeps the rows while nothing changes.
    private static func checkProfileCard(_ client: Client) {
        client.chooseProfile("auto")
        client.rebuildClientHome()
        func rows() -> [ProfileButton] { client.quickProfileCard.subviews.compactMap { $0 as? ProfileButton } }
        precondition(rows().map(\.title) == ["Automático", "Trabalho / Desktop", "Jogos", "Teste"])
        precondition(rows().filter(\.selected).map(\.title) == ["Automático"])
        let before = rows()
        client.rebuildClientHome()
        precondition(zip(before, rows()).allSatisfy { $0 === $1 })
        before[1].onClick?()
        precondition(client.profiles.activeID == "desktop" && client.sessionEnvironment()["STREAM_MOUSE"] == "absolute")
        client.rebuildClientHome()
        precondition(rows().filter(\.selected).map(\.title) == ["Trabalho / Desktop"])
        // Only the profiles of the person can be renamed or removed.
        let icons = client.quickProfileCard.subviews.compactMap { $0 as? Btn }.filter(\.iconOnly).map(\.title)
        precondition(icons == ["Renomear Teste", "Excluir Teste"])
        precondition(client.quickProfileCard.subviews.allSatisfy { client.quickProfileCard.bounds.contains($0.frame) || $0.isHidden })
        precondition(client.paletteItems().filter { $0.group == "Perfis" }.map(\.title)
            == ["Perfil Automático", "Perfil Trabalho / Desktop", "Perfil Jogos", "Perfil Teste"])
    }

    private static func checkClipboard(_ client: Client) {
        let board = NSPasteboard(name: NSPasteboard.Name("local.stream.test.\(UUID().uuidString)"))
        defer { board.releaseGlobally() }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("stream-clip-\(UUID().uuidString)")
        try! FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        func image(_ side: Int, noise: Bool = false) -> NSBitmapImageRep {
            let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8,
                samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: side * 4, bitsPerPixel: 32)!
            var random = SystemRandomNumberGenerator()
            for i in 0..<(side * side * 4) { rep.bitmapData![i] = noise && i % 4 != 3 ? UInt8.random(in: 0...255, using: &random) : 255 }
            return rep
        }
        let png = image(8).representation(using: .png, properties: [:])!
        let warn = { (code: UInt8) in Data([5, code]) }
        func sent(_ expected: [(Int, Data)], _ line: UInt = #line, _ fill: () -> Void) {
            board.clearContents()
            fill()
            let got = Client.clipMessages(board)
            precondition(got.map(\.kind) == expected.map(\.0) && got.map(\.data) == expected.map(\.1),
                "line \(line): \(got.map { "\($0.kind) \([UInt8]($0.data.prefix(8))) \($0.data.count)" })", line: line)
        }
        func text(_ value: String) { board.setString(value, forType: .string) }
        func both(_ value: String) -> Data {
            let bytes = Data(value.utf8)
            return Data([4, UInt8(bytes.count >> 24), UInt8(bytes.count >> 16 & 255), UInt8(bytes.count >> 8 & 255), UInt8(bytes.count & 255)]) + bytes + png
        }

        sent([]) {}
        sent([(1, Data("ação\n🔊".utf8))]) { text("ação\n🔊") }
        sent([(1, Data("ab".utf8))]) { text("a\0b") }
        let short = String(repeating: "x", count: 16384), long = short + "é"
        sent([(1, Data(short.utf8))]) { text(short) }
        sent([(32, Data([3]) + Data(long.utf8))]) { text(long) }
        let limit = String(repeating: "x", count: Client.clipLimit)
        sent([(32, Data([3]) + Data(limit.utf8))]) { text(limit) }
        sent([(32, warn(1))]) { text(limit + "x") }

        sent([(32, Data([1]) + png)]) { board.setData(png, forType: .png) }
        for value in ["A1\tB1", "https://a.com/x.png", long] {
            sent([(32, both(value))]) { text(value); board.setData(png, forType: .png) }
        }
        sent([(32, warn(1)), (32, Data([1]) + png)]) { text(limit + "x"); board.setData(png, forType: .png) }
        // Only TIFF, as in most programs of the Mac.
        board.clearContents()
        text("A1"); board.setData(image(8).tiffRepresentation!, forType: .tiff)
        let converted = Client.clipMessages(board)
        precondition(converted.count == 1 && converted[0].kind == 32 && converted[0].data.prefix(7) == Data([4, 0, 0, 0, 2]) + Data("A1".utf8))
        precondition(converted[0].data.dropFirst(7).starts(with: HostPanel.pngSig))
        // An image over the limit stays behind when there is text, and warns on its own.
        let heavy = image(1100, noise: true).representation(using: .png, properties: [:])!
        precondition(heavy.count > Client.clipLimit)
        sent([(1, Data("A1".utf8))]) { text("A1"); board.setData(heavy, forType: .png) }
        sent([(32, warn(1))]) { board.setData(heavy, forType: .png) }

        let small = dir.appendingPathComponent("nota é.txt"), other = dir.appendingPathComponent("b.txt"), big = dir.appendingPathComponent("filme.bin")
        let folder = dir.appendingPathComponent("pasta", isDirectory: true)
        try! Data("ola".utf8).write(to: small)
        try! Data("b".utf8).write(to: other)
        try! Data(count: Client.clipLimit + 1).write(to: big)
        try! FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        func files(_ urls: [URL], named: Bool = false) {
            board.writeObjects(urls.map { url in
                let item = NSPasteboardItem()
                item.setString(url.absoluteString, forType: .fileURL)
                // Finder also puts the name and the icon there.
                if named { item.setString(url.lastPathComponent, forType: .string); item.setData(png, forType: .png) }
                return item
            })
        }
        let name = Data(small.lastPathComponent.utf8)
        sent([(32, Data([2, 0, UInt8(name.count)]) + name + Data("ola".utf8))]) { files([small], named: true) }
        sent([(32, warn(1)), (1, Data("filme.bin".utf8))]) { files([big], named: true) }
        sent([(32, warn(1))]) { files([big]) }
        sent([(32, warn(2))]) { files([small, other]) }
        sent([(32, warn(2)), (1, name + Data("\nb.txt".utf8))]) { files([small, other], named: true) }
        sent([(32, warn(2))]) { files([folder]) }
        sent([(32, warn(2))]) { files([dir.appendingPathComponent("sumiu.txt")]) }

        // What arrives replaces the copy only when it is whole.
        func arrives(_ raw: Data) -> Bool {
            board.clearContents()
            let before = board.changeCount
            let done = HostPanel.applyRichClipboard(raw, to: board) != nil
            precondition(done == (board.changeCount != before))
            return done
        }
        precondition(arrives(Data([3]) + Data(long.utf8)))
        precondition(board.string(forType: .string) == long && board.data(forType: .png) == nil)
        for value in ["A1\tB1", long] {
            precondition(arrives(both(value)))
            precondition(board.string(forType: .string) == value && board.data(forType: .png) == png)
            precondition(board.pasteboardItems?.count == 1)
        }
        precondition(arrives(Data([1]) + png) && board.data(forType: .png) == png && board.string(forType: .string) == nil)
        let whole = both("A1")
        let broken: [[UInt8]] = [[], [3], [3, 0], [3, 0xff], [3, 97, 0], [4], [4, 0, 0, 0, 1], [4, 255, 255, 255, 255, 65],
            [5, 0], [5, 1], [5, 2], [6, 1]]
        for bytes in broken { precondition(!arrives(Data(bytes))) }
        let empty: Data = Data([4, 0, 0, 0, 0]) + png, over: Data = Data([3]) + Data((limit + "x").utf8)
        precondition(!arrives(empty) && !arrives(over) && !arrives(Data(whole.prefix(whole.count - png.count + 4))))

        client.notes = []
        for code in ["16", "17", "17", "18"] { precondition(client.devices("notice " + code)) }
        precondition(client.devices("notice 99"))
        precondition(client.notes == [HostPanel.notices["16"]!, HostPanel.notices["17"]!, HostPanel.notices["18"]!])
        client.notes = []
    }
}
