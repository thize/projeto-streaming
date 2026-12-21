import Cocoa

enum ClientTest {
    static func run(_ client: Client) {
        for value in ["","12345678901","1234567890á","test-only-pass ","test-only-\npass",String(repeating:"a",count:129)] {
            precondition(AccessForm.code(value,guest:true) == nil)
        }
        for n in [12,128] {
            let value = String(repeating:"~",count:n)
            precondition(AccessForm.code(value,guest:true) == "pw:"+value)
        }
        precondition(AccessForm.code("pw:test-only-pass",guest:false) == nil)
        precondition(AccessForm.code(" pairing abc.xyz\n",guest:false) == "abc.xyz")
        precondition(AccessForm.code("",guest:false) == "")
        let flags = ["STREAM_LISTEN","STREAM_MIC","STREAM_CLIPBOARD","STREAM_PREVIEW","STREAM_SELECTED_SCREEN","STREAM_VIRTUAL_PAD","STREAM_RUMBLE","STREAM_CAMERA_APPS"]
        func check(_ allowed:Int) {
            // Exercise the final process boundary even with stale checkbox values.
            client.options.forEach { $0.state = .on }
            let inherited = ["STREAM_PAD":"1", "STREAM_VIRTUAL_PAD":"1"]
            let env = inherited.merging(client.sessionEnvironment()) { _, new in new }
            precondition(env["STREAM_PAD"] == "0")
            client.options[5].state = .off
            let disabled = inherited.merging(client.sessionEnvironment()) { _, new in new }
            precondition(disabled["STREAM_PAD"] == "0" && disabled["STREAM_VIRTUAL_PAD"] == "0")
            client.options[5].state = .on
            for (i,name) in flags.enumerated() {
                precondition(env[name] == (i<allowed ? "1" : "0"))
            }
            precondition(env["STREAM_MOUSE"] == (allowed == 1 ? "off" : "absolute"))
            precondition(env["STREAM_NEARBY_EXTRAS"] == (allowed == 8 ? "1" : "0"))
        }
        client.changeMode()
        check(8)
        client.clearTemporaryAccess()
        let edited = Notification(name:NSControl.textDidChangeNotification)
        func cleared() {
            precondition([1,2,3,7].allSatisfy { client.options[$0].state == .off })
            precondition([0,4,5,6].allSatisfy { client.options[$0].state == .on })
        }
        func grant(_ i:Int, allowed:Bool = true) {
            client.options[i].state = .on
            client.requestGrant(client.options[i]) { _, complete in
                precondition(i != 2)
                complete(allowed)
            }
        }
        client.ip.stringValue = ""
        grant(2)
        cleared()
        client.ip.stringValue = "192.168.1.2"
        grant(1,allowed:false)
        cleared()
        for index in [1,2,3,7] {
            grant(index)
            precondition(client.grantsMatchDestination() && client.sessionEnvironment()[flags[index]] == "1")
            client.controlTextDidChange(edited)
            cleared()
        }
        grant(1)
        grant(2)
        grant(3)
        grant(7)
        precondition(client.options[3].state == .off && client.options[7].state == .on)
        client.comboBoxSelectionDidChange(edited)
        cleared()
        var pending: ((Bool) -> Void)?
        client.options[3].state = .on
        client.requestGrant(client.options[3]) { _, complete in pending = complete }
        precondition(!client.button.isEnabled)
        client.ip.stringValue = "192.168.1.3"
        client.controlTextDidChange(edited)
        client.ip.stringValue = "192.168.1.2"
        grant(2)
        pending!(true)
        precondition(client.button.isEnabled && client.options[3].state == .off && client.options[2].state == .on)
        client.clearTemporaryAccess()
        cleared()
        grant(1)
        client.ip.stringValue = "192.168.1.4"
        precondition(!client.grantsMatchDestination())
        client.connect()
        precondition(client.process == nil)
        cleared()
        grant(1)
        client.manual.state = .on
        client.selectManual()
        precondition(client.options[1].state == .off)
        grant(1)
        client.token.stringValue = "new invitation"
        client.controlTextDidChange(edited)
        precondition(client.options[1].state == .off)
        print("OK temporary grants cleared on address, selection, mode, invitation and explicit reset; delayed authorization ignored")
        check(2)
        client.unsaved = true
        client.token.stringValue = "invitation"
        client.guest.state = .on
        client.selectGuest()
        precondition(client.token.stringValue.isEmpty)
        precondition([1,2,3,4,7].allSatisfy { client.options[$0].state == .off })
        check(1)
        client.token.stringValue = "test-only-pass"
        client.manual.state = .on
        client.selectManual()
        precondition(client.token.stringValue.isEmpty)
        check(2)
        let host = "fd12::10"
        let certificate = String(repeating: "a", count: 64)
        func endSession(_ stage: String, success: Bool = false) {
            client.ip.stringValue = host
            client.nearbyEndpoint = client.token.isHidden ? StreamAddress(host)!.endpoint : nil
            client.stage = ""
            client.update("peer-cert " + certificate)
            client.stage = stage
            client.finish(success)
        }
        client.unsaved = false
        endSession("connected")
        precondition(client.retryEndpoint == nil)
        client.guest.state = .on
        client.selectGuest()
        endSession("connected")
        precondition(client.retryEndpoint == nil)
        client.guest.state = .off
        client.selectGuest()
        for stage in ["auth","certificate","trusted","cancelled","authenticated","negotiating"] {
            endSession(stage)
            precondition(client.retryEndpoint == nil)
        }
        endSession("connected", success:true)
        precondition(client.retryEndpoint == nil)
        client.unsaved = true
        endSession("connected")
        precondition(client.retryEndpoint == nil)
        client.unsaved = false
        client.options.forEach { $0.state = .on }
        endSession("connected")
        precondition(client.button.title == "Reconectar" && client.retryEndpoint == "[fd12::10]:4343")
        let env = client.sessionEnvironment()
        precondition(env[flags[4]] == "1" && !client.options[4].isEnabled)
        client.options[4].state = .off
        precondition(client.nearbyArguments("[fd12::10]:4343") == ["reconnect", "[fd12::10]:4343", certificate])
        precondition(client.sessionEnvironment()[flags[4]] == "1")
        for i in [1,2,3,7] { precondition(env[flags[i]] == "0") }
        client.ip.stringValue = "192.168.1.5"
        client.connect()
        precondition(client.process == nil && client.retryEndpoint == nil && client.button.title == "Conectar")
        endSession("connected")
        client.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification))
        precondition(client.retryEndpoint == nil)
        endSession("connected")
        client.manual.state = .on
        client.selectManual()
        precondition(client.retryEndpoint == nil)
        precondition(client.sessionEnvironment()["STREAM_OVERLAY"] == "0")
        client.overlayOption.state = .on
        precondition(client.sessionEnvironment()["STREAM_OVERLAY"] == "1")
        client.overlayOption.state = .off

        // Permanent saved devices (Moonlight/Artemis model): paired devices persist forever, guests never save.
        let suiteName = "local.stream.test.saved.\(UUID().uuidString)"
        let testDefaults = UserDefaults(suiteName: suiteName)!
        defer { testDefaults.removePersistentDomain(forName: suiteName) }
        client.savedDevices = SavedDeviceStore(defaults: testDefaults)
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
        precondition(client.savedDevices.devices[0].vaultIds == ["lan-" + String(certificate.prefix(40))])

        // Rename, pin favorite, reload from UserDefaults (simulated app restart), and verify DHCP IP update by cert fingerprint.
        client.savedDevices.rename(endpoint: "100.64.10.42:4343", name: "  PC Gamer\n ")
        client.savedDevices.toggleFavorite(endpoint: "100.64.10.42:4343")
        let reloaded = SavedDeviceStore(defaults: testDefaults)
        precondition(reloaded.devices.count == 1 && reloaded.devices[0].name == "PC Gamer" && reloaded.devices[0].favorite)
        reloaded.remember(address: "192.168.1.50", fingerprint: certificate)
        precondition(reloaded.devices.count == 1 && reloaded.devices[0].endpoint == "192.168.1.50:4343" && reloaded.devices[0].name == "PC Gamer" && reloaded.devices[0].favorite)
        let merged = reloaded.mergedAddresses(nearby: ["192.168.1.99", "192.168.1.50"])
        precondition(merged == ["192.168.1.50", "192.168.1.99"])

        // Guest password sessions must NEVER auto-save a device.
        client.savedDevices = reloaded
        client.guest.state = .on
        client.selectGuest()
        client.ip.stringValue = "192.168.1.88"
        client.update("connected")
        precondition(client.savedDevices.devices.count == 1)

        // Manual invite saves only when not marked unsaved, and forgetDevice removes permanently.
        client.guest.state = .off
        client.manual.state = .on
        client.selectManual()
        client.ip.stringValue = "fd12::10"
        client.unsaved = true
        client.update("connected")
        precondition(client.savedDevices.devices.count == 1)
        client.unsaved = false
        client.update("connected")
        precondition(client.savedDevices.devices.count == 2)
        client.forgetDevice(endpoint: "[fd12::10]:4343", purgeKeychain: false)
        precondition(client.savedDevices.devices.count == 1)

        print("OK permanent saved devices persist across restart, merge with LAN scan, preserve name on IP change, and never save guests")
        print("OK nearby reconnect eligibility, address binding and temporary permissions")
        print("OK local, manual and guest access, password boundaries and credential clearing")
    }
}
