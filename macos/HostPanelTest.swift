import Cocoa

@main struct HostPanelTest {
    static func testLibrary() {
        var apps = HostPanel.AppLibrary()
        let start = Date(timeIntervalSince1970:1000)
        let existing = HostPanel.AppInstance(pid:100,launched:start.addingTimeInterval(-1))
        let created = HostPanel.AppInstance(pid:101,launched:start.addingTimeInterval(1))
        let replaced = HostPanel.AppInstance(pid:101,launched:start.addingTimeInterval(2))
        var running = [0:existing]
        precondition(apps.request(0,count:24,running:running) == nil)
        apps.nonce = "123"
        for byte in 0...255 {
            let request = apps.request(byte,count:24,running:running)
            precondition((request != nil) == (byte < 24 || (32...55).contains(byte)))
            if let request {
                precondition(request.index == byte % 32 && request.close == (byte >= 32))
                precondition(!apps.permits(request,confirmed:false,running:running))
            }
        }
        precondition(apps.request(34,count:2,running:running) == nil)
        let resume = apps.request(0,count:2,running:running)!
        precondition(apps.permits(resume,confirmed:true,running:running))
        precondition(!apps.recordLaunch(existing,at:0,started:start))
        let foreign = apps.request(32,count:2,running:running)!
        precondition(!apps.permits(foreign,confirmed:true,running:running))
        let open = apps.request(1,count:2,running:running)!
        precondition(apps.permits(open,confirmed:true,running:running))
        running[1] = created
        precondition(!apps.permits(open,confirmed:true,running:running))
        precondition(apps.recordLaunch(created,at:1,started:start))
        let close = apps.request(33,count:2,running:running)!
        precondition(apps.permits(close,confirmed:true,running:running))
        precondition(!apps.permits(close,confirmed:false,running:running))
        apps.nonce = nil
        precondition(!apps.permits(close,confirmed:true,running:running))
        apps.nonce = "456"
        precondition(!apps.permits(close,confirmed:true,running:running))
        let retry = apps.request(33,count:2,running:running)!
        precondition(apps.permits(retry,confirmed:true,running:running))
        let state = apps.snapshot(running)
        let data = try! JSONEncoder().encode(state)
        let json = try! JSONSerialization.jsonObject(with:data) as! [String:Any]
        precondition(json["v"] as? Int == 1 && json["result"] as? String == "state")
        precondition(json["running"] as? [Int] == [0,1] && json["owned"] as? [Int] == [1])
        precondition(json["index"] as? Int == -1)
        running[1] = replaced
        precondition(!apps.permits(retry,confirmed:true,running:running))
        precondition(apps.snapshot(running).owned.isEmpty)
        running[1] = nil
        let closed = apps.snapshot(running,result:"closed",index:1)
        precondition(closed.running == [0] && closed.owned.isEmpty && closed.result == "closed")
        print("OK library requests, local consent, ownership, nonce, PID reuse and JSON")
    }
    static func main() {
        testLibrary()
        for video in [false,true] {
            for control in [false,true] {
                let text = HostPanel.permissionReport(capture:video,input:control)
                precondition(text.contains("Gravação de Tela disponível") == video)
                precondition(text.contains("Acessibilidade disponível") == control)
                precondition(text.contains("Somente visualizar") == !control)
            }
        }
        for control in [false, true] {
            var watch = HostPanel.PermissionWatch(control: control)
            precondition(watch.check(capture: false, input: false) == nil)
            precondition(watch.check(capture: true, input: true) == nil)
            precondition(watch.check(capture: true, input: false) == (control ? "Acessibilidade" : nil))
            precondition(watch.check(capture: false, input: false) == "Gravação de Tela")
        }
        _ = NSApplication.shared
        let host = HostPanel()
        let content = host.window.contentView!
        let ceiling = HostPanel.maxBitrateOptions[4]
        precondition(ceiling.kbps == 12000)
        // Host exposes bitrate ceiling only (no resolution/FPS presets — those belong to the Client).
        let settingsView = host.makeSettingsView()
        let menu = settingsView.subviews.compactMap { $0 as? NSPopUpButton }.first {
            $0.itemTitles.contains("Sem limite (até 500 Mbps)")
        }!
        precondition(menu.numberOfItems == 5)
        menu.selectItem(at: 4)
        precondition(menu.titleOfSelectedItem == ceiling.title)
        precondition(HostPanel.parsePerms("0x15", profile: "View") == 0x15)
        precondition(HostPanel.parsePerms(nil, profile: "Desktop") == HostPanel.permAll)
        precondition(HostPanel.parsePerms(nil, profile: "View") == 0)
        let permBtns = [host.permCtrlBtn, host.permMicBtn, host.permCamBtn, host.permClipBtn, host.permDispBtn, host.permAppsBtn]
        for (i, a) in permBtns.enumerated() {
            precondition(content.bounds.contains(a.frame))
            for (j, b) in permBtns.enumerated() where j > i {
                precondition(!a.frame.intersects(b.frame))
            }
        }
        precondition(settingsView.subviews.compactMap { $0 as? NSPopUpButton }.allSatisfy {
            !$0.itemTitles.contains("Rede limitada · 720p · 30 fps · 1,5 Mbps")
        })
        let header = content.subviews.filter { $0.frame.minY == 596 }
        precondition(header.count == 2)
        for view in header {
            precondition(content.bounds.contains(view.frame))
            precondition(view.fittingSize.width <= view.frame.width)
            for neighbor in header where neighbor !== view {
                precondition(!view.frame.intersects(neighbor.frame))
            }
        }
        let button = header.compactMap { $0 as? NSButton }.first { $0.title == "Permissões…" }
        precondition(button?.target === host && button?.action != nil)
        // Confirm "Criar sala…" button is completely gone.
        precondition(content.subviews.compactMap { $0 as? NSButton }.allSatisfy {
            !$0.title.contains("sala")
        })

        // Inline missing-permissions banner & Settings deep-link buttons across all 4 states.
        var openedURLs: [URL] = []
        host.openSettingsURL = { url in openedURLs.append(url); return true }
        host.permissionProvider = { (false, false) }
        host.refreshPermissionStatus()
        precondition(host.hasMissingPermissions)
        precondition(!host.permScreenBtn.isHidden && !host.permAccessBtn.isHidden)
        precondition(!host.permScreenBtn.frame.intersects(host.permAccessBtn.frame))
        precondition(content.bounds.contains(host.permScreenBtn.frame) && content.bounds.contains(host.permAccessBtn.frame))
        precondition(host.permScreenBtn.fittingSize.width <= host.permScreenBtn.frame.width)
        precondition(host.permAccessBtn.fittingSize.width <= host.permAccessBtn.frame.width)
        host.permScreenBtn.performClick(nil)
        host.permAccessBtn.performClick(nil)
        precondition(openedURLs == [HostPanel.screenCaptureSettingsURL, HostPanel.accessibilitySettingsURL])

        host.permissionProvider = { (false, true) }
        host.refreshPermissionStatus()
        precondition(host.hasMissingPermissions && !host.permScreenBtn.isHidden && host.permAccessBtn.isHidden)
        precondition(host.permScreenBtn.fittingSize.width <= host.permScreenBtn.frame.width)

        host.permissionProvider = { (true, false) }
        host.refreshPermissionStatus()
        precondition(host.hasMissingPermissions && host.permScreenBtn.isHidden && !host.permAccessBtn.isHidden)
        precondition(host.permAccessBtn.fittingSize.width <= host.permAccessBtn.frame.width)

        host.permissionProvider = { (true, true) }
        host.refreshPermissionStatus()
        precondition(!host.hasMissingPermissions && host.permScreenBtn.isHidden && host.permAccessBtn.isHidden)

        // Verify report no longer mentions "Criar sala".
        precondition(!HostPanel.permissionReport(capture: false, input: false).contains("Criar sala"))
        // Host no longer exposes an IP selector popup (listens on all local IPv4 + IPv6 interfaces).
        precondition(settingsView.subviews.compactMap { $0 as? NSPopUpButton }.allSatisfy {
            !$0.itemTitles.contains("127.0.0.1") && !$0.itemTitles.contains("::1")
        })
        precondition(!host.localIPs.isEmpty)
        print("OK host layout and all four permission combinations and permission loss")
    }
}
