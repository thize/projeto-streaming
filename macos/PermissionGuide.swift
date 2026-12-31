import AppKit
import AVFoundation

// A drop is only a request. Only macOS can confirm authorization.
private final class BundleRow: NSView, NSDraggingSource {
    var dropped: (() -> Void)?
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { super.hitTest(point) == nil ? nil : self }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .openHand) }
    override func mouseDown(with event: NSEvent) {}
    override func mouseDragged(with event: NSEvent) {
        guard let rep = bitmapImageRepForCachingDisplay(in: bounds) else { return }
        cacheDisplay(in: bounds, to: rep)
        let image = NSImage(size: bounds.size)
        image.addRepresentation(rep)
        let item = NSDraggingItem(pasteboardWriter: Bundle.main.bundleURL as NSURL)
        item.setDraggingFrame(bounds, contents: image)
        beginDraggingSession(with: [item], event: event, source: self)
    }
    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .outsideApplication ? [.copy, .link, .generic] : []
    }
    func draggingSession(_ session: NSDraggingSession, willBeginAt point: NSPoint) { alphaValue = 0 }
    func draggingSession(_ session: NSDraggingSession, endedAt point: NSPoint, operation: NSDragOperation) {
        alphaValue = 1
        if !operation.isEmpty { dropped?() }
    }
}

final class PermissionGuide {
    enum Access {
        case screen, control, mic, camera, network
        var draggable: Bool { self == .screen || self == .control }
        var granted: Bool {
            switch self {
            case .screen: return CGPreflightScreenCaptureAccess()
            case .control: return AXIsProcessTrusted()
            case .mic: return AVCaptureDevice.authorizationStatus(for: .audio) == .authorized
            case .camera: return AVCaptureDevice.authorizationStatus(for: .video) == .authorized
            case .network: return false // Discovery retries independently. Never infer access from an empty LAN.
            }
        }
    }

    static func next(_ status: HostPanel.PermissionStatus) -> Access? {
        if !status.capture { return .screen }
        return status.input ? nil : .control
    }

    private var floating: NSPanel?
    private var timer: Timer?
    private var sheet: NSPanel?
    private var check: Timer?
    private var seen = false
    private var dropped = false
    deinit { timer?.invalidate(); check?.invalidate() }

    func present(in window: NSWindow, host: HostPanel) {
        guard window.attachedSheet == nil else { return }
        host.refreshPermissionStatus()
        guard host.hasMissingPermissions else {
            Toast.show("Gravação de Tela e Acessibilidade já estão permitidas.", in: window)
            return
        }
        let screen = Btn("Permitir", .primary, onClick: { [weak host] in host?.openScreenCaptureSettings() })
        let control = Btn("Permitir", .primary, onClick: { [weak host] in host?.openAccessibilitySettings() })
        let hint = NSTextField(wrappingLabelWithString: "")
        let panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 510, height: 390),
                            styleMask: [.titled], backing: .buffered, defer: false)
        panel.title = "Permissões deste Mac"
        panel.isReleasedWhenClosed = false
        sheet = panel
        let body = panel.contentView!
        let icon = NSImageView(image: NSApp.applicationIconImage)
        icon.frame = NSRect(x: 231, y: 325, width: 48, height: 48)
        body.addSubview(icon)
        let title = NSTextField(labelWithString: "Compartilhe este Mac com o Stream")
        title.font = .systemFont(ofSize: 20, weight: .semibold)
        title.frame = NSRect(x: 10, y: 288, width: 490, height: 30)
        title.alignment = .center
        body.addSubview(title)
        addStep(body, y: 201, icon: "display", title: "Gravação de Tela",
                detail: "Permite transmitir a imagem deste Mac.", button: screen)
        addStep(body, y: 121, icon: "accessibility", title: "Acessibilidade",
                detail: "Opcional para quem só quer ver a tela.", button: control)
        hint.frame = NSRect(x: 26, y: 61, width: 458, height: 46)
        hint.textColor = .secondaryLabelColor
        body.addSubview(hint)
        let finish = Btn("Agora não", .normal, onClick: { [weak window, weak panel] in
            if let panel { window?.endSheet(panel) }
        })
        finish.keyEquivalent = "\u{1b}"
        finish.frame = NSRect(x: 309, y: 16, width: 177, height: 32)
        body.addSubview(finish)
        let restart = Btn("Reabrir Stream", .normal, onClick: { [weak host] in host?.relaunchStreamApp() })
        restart.frame = NSRect(x: 24, y: 16, width: 145, height: 32)
        body.addSubview(restart)
        func update() {
            let state = host.permissionStatus
            screen.title = state.capture ? "Permitida ✓" : "Permitir"
            control.title = state.input ? "Permitida ✓" : "Permitir"
            screen.isEnabled = Self.next(state) == .screen
            control.isEnabled = Self.next(state) == .control
            restart.isHidden = state.capture
            finish.title = state.capture ? "Somente visualizar" : "Agora não"
            hint.stringValue = state.capture ? "Para controlar mouse e teclado remotamente, permita Acessibilidade." :
                "Ative o Stream nos Ajustes. Se o macOS pedir, reabra o app. Você ainda pode conectar a outro computador."
        }
        update()
        check = Timer.scheduledTimer(withTimeInterval: 0.6, repeats: true) { [weak window, weak panel] timer in
            guard let window, let panel, window.attachedSheet === panel else { timer.invalidate(); return }
            let snap = host.permissionProvider()
            if snap != (host.permissionStatus.capture, host.permissionStatus.input) { host.refreshPermissionStatus() }
            if host.permissionStatus.allGranted {
                timer.invalidate()
                window.endSheet(panel)
                return
            }
            update()
        }
        window.beginSheet(panel) { [weak self] _ in
            self?.check?.invalidate()
            self?.check = nil
            self?.sheet = nil
            self?.stop()
        }
    }

    private func addStep(_ body: NSView, y: CGFloat, icon: String, title: String, detail: String, button: Btn) {
        let row = NSView(frame: NSRect(x: 24, y: y, width: 462, height: 70))
        row.wantsLayer = true
        row.layer?.cornerRadius = 14
        row.layer?.backgroundColor = NSColor.gray.withAlphaComponent(0.11).cgColor
        let symbol = NSImageView(image: NSImage(systemSymbolName: icon, accessibilityDescription: nil)!)
        symbol.symbolConfiguration = .init(pointSize: 23, weight: .medium)
        symbol.contentTintColor = .controlAccentColor
        symbol.frame = NSRect(x: 12, y: 17, width: 38, height: 36)
        row.addSubview(symbol)
        let name = NSTextField(labelWithString: title)
        name.font = .systemFont(ofSize: 15, weight: .semibold)
        name.frame = NSRect(x: 61, y: 35, width: 270, height: 21)
        row.addSubview(name)
        let help = NSTextField(labelWithString: detail)
        help.font = .systemFont(ofSize: 12)
        help.textColor = .secondaryLabelColor
        help.frame = NSRect(x: 61, y: 14, width: 270, height: 18)
        row.addSubview(help)
        button.frame = NSRect(x: 336, y: 19, width: 112, height: 32)
        row.addSubview(button)
        body.addSubview(row)
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        floating?.close()
        floating = nil
    }

    func follow(_ access: Access) {
        stop()
        guard Bundle.main.bundleURL.pathExtension == "app", !access.granted else { return }
        seen = false
        dropped = false
        let deadline = Date().addingTimeInterval(180)
        timer = Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { [weak self] _ in
            guard let self else { return }
            let front = NSWorkspace.shared.frontmostApplication
            let settings = front?.bundleIdentifier == "com.apple.systempreferences"
            if access.granted {
                self.stop()
                if settings { NSApp.activate(ignoringOtherApps: true) }
                return
            }
            if Date() > deadline || (self.seen && NSApp.isActive) { self.stop(); return }
            guard settings, let front, !self.dropped, let bounds = Self.settingsBounds(front.processIdentifier) else {
                self.floating?.orderOut(nil)
                return
            }
            self.seen = true
            let frame = Self.frame(bounds, drag: access.draggable)
            if self.floating == nil { self.floating = self.makePanel(frame, drag: access.draggable) }
            if self.floating?.frame != frame { self.floating?.setFrame(frame, display: true) }
            if self.floating?.isVisible == false { self.floating?.orderFrontRegardless() }
        }
    }

    // Query only public window geometry, never screen pixels or window titles.
    private static func settingsBounds(_ pid: pid_t) -> NSRect? {
        guard let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], 0)
            as? [[String: Any]], let primary = NSScreen.screens.first else { return nil }
        for window in windows where window["kCGWindowOwnerPID"] as? Int32 == pid && window["kCGWindowLayer"] as? Int == 0 {
            guard let dict = window["kCGWindowBounds"] as? NSDictionary,
                  var rect = CGRect(dictionaryRepresentation: dict), rect.width >= 560, rect.height >= 300 else { continue }
            rect.origin.y = primary.frame.maxY - rect.maxY
            return rect
        }
        return nil
    }

    static func frame(_ bounds: NSRect, drag: Bool) -> NSRect {
        let width = min(530, bounds.width - 260)
        return NSRect(x: bounds.maxX - width - 16, y: bounds.minY + 20, width: width, height: drag ? 110 : 68)
    }

    private func makePanel(_ frame: NSRect, drag: Bool) -> NSPanel {
        let panel = NSPanel(contentRect: frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.isReleasedWhenClosed = false
        panel.hidesOnDeactivate = false
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        let view = NSVisualEffectView(frame: NSRect(origin: .zero, size: frame.size))
        view.material = .popover
        view.state = .active
        view.wantsLayer = true
        view.layer?.cornerRadius = 16
        view.layer?.masksToBounds = true
        panel.contentView = view
        let back = Btn("‹", .normal, onClick: { [weak self] in
            self?.stop()
            NSApp.activate(ignoringOtherApps: true)
        })
        back.setAccessibilityLabel("Voltar ao Stream")
        back.frame = NSRect(x: 11, y: 18, width: 32, height: 32)
        view.addSubview(back)
        let arrow = NSImageView(image: NSImage(systemSymbolName: "arrow.up.circle.fill", accessibilityDescription: nil)!)
        arrow.symbolConfiguration = .init(pointSize: 24, weight: .bold)
        arrow.contentTintColor = .systemBlue
        arrow.frame = NSRect(x: 53, y: frame.height - 49, width: 31, height: 31)
        view.addSubview(arrow)
        let hint = NSTextField(wrappingLabelWithString: drag ? "Arraste o Stream para a lista acima ou ative a chave." : "Ative o Stream na lista acima e volte ao aplicativo.")
        hint.frame = NSRect(x: 91, y: frame.height - 55, width: frame.width - 105, height: 45)
        hint.autoresizingMask = [.width]
        view.addSubview(hint)
        if drag {
            let row = BundleRow(frame: NSRect(x: 53, y: 12, width: frame.width - 68, height: 43))
            row.autoresizingMask = [.width]
            row.wantsLayer = true
            row.layer?.backgroundColor = NSColor.gray.withAlphaComponent(0.16).cgColor
            row.layer?.cornerRadius = 9
            let icon = NSImageView(image: NSApp.applicationIconImage)
            icon.frame = NSRect(x: 8, y: 5, width: 33, height: 33)
            row.addSubview(icon)
            let label = NSTextField(labelWithString: "Stream")
            label.frame = NSRect(x: 48, y: 12, width: 150, height: 19)
            row.addSubview(label)
            row.dropped = { [weak self] in self?.dropped = true; self?.floating?.orderOut(nil) }
            view.addSubview(row)
        }
        return panel
    }
}
