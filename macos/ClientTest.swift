import Cocoa

enum ClientTest {
    static func run(_ client: Client) {
        let suiteName = "local.stream.test.client.\(UUID().uuidString)"
        let testDefaults = UserDefaults(suiteName: suiteName)!
        defer { testDefaults.removePersistentDomain(forName: suiteName) }
        client.defaults = testDefaults
        client.savedDevices = SavedDeviceStore(defaults: testDefaults)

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
        // yuv444 now defaults to false (matching backend fix to prevent black screens).
        client.accessibilityGranted = { true }
        client.loadPersistedClientSettings()
        precondition(client.yuv444Option.state == .off)
        client.sessionModeControl.selectedSegment = 0
        client.sessionModeChanged()
        precondition(client.yuv444Option.state == .off)
        precondition(client.mouseModeControl.selectedSegment == 0)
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
        client.sessionModeChanged()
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
        client.commandAsControlOption.state = .off
        client.savePersistedClientSettings()

        // A manual bitrate is a ceiling unless the fixed rate was asked for.
        assert(client.sessionEnvironment()["STREAM_CLIENT_ADAPT"] == "1")
        client.applyBitrate(mbps: 40)
        assert(client.sessionEnvironment()["STREAM_CLIENT_ADAPT"] == "1")
        assert(client.sessionEnvironment()["STREAM_CLIENT_KBPS"] == "40000")
        client.fixedRateOption.state = .on
        client.savePersistedClientSettings()
        assert(client.sessionEnvironment()["STREAM_CLIENT_ADAPT"] == "0")
        assert(client.defaults.bool(forKey: "client.fixedRate"))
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
        precondition(vEnv["STREAM_MOUSE"] == "relative")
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

        client.update("waiting-video")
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

        // Session log redaction check.
        let redacted = StreamLogStore.redact("pin 4829 password=supersecret")
        precondition(!redacted.contains("4829") && !redacted.contains("supersecret"))

        print("OK ResolutionCatalog, virtual display, unified webcam, Artemis bitrate, persistent settings, PIN events, saved devices, structured errors, focus preservation, and log redaction")
    }
}
