import Cocoa
import Darwin
import Security
import UniformTypeIdentifiers

// Only for the CLI child launched by a sharing panel. Keep the original
// Process alive through shutdown, even if a new session replaces it.
enum SharingService {
    static func stop(_ child: Process?, commands: FileHandle?) {
        defer { try? commands?.close() }
        guard let child, child.isRunning else { return }
        // Arm before writing: a stalled child can also leave a full input pipe.
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + 1) {
            if child.isRunning { child.terminate() }
        }
        try? commands?.write(contentsOf: Data("quit\n".utf8))
    }
}

private enum HostTheme {
    private static func dynamic(_ light: UInt32, _ dark: UInt32) -> NSColor {
        NSColor(name: nil) { appearance in
            let hex = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
            return NSColor(
                srgbRed: CGFloat((hex >> 16) & 0xff) / 255,
                green: CGFloat((hex >> 8) & 0xff) / 255,
                blue: CGFloat(hex & 0xff) / 255,
                alpha: 1
            )
        }
    }
    static let canvas = dynamic(0xe9edf2, 0x12171e)
    static let card = dynamic(0xffffff, 0x1a2029)
    static let soft = dynamic(0xf5f7fa, 0x242d39)
    static let accentSoft = dynamic(0xecf4ff, 0x213248)
    static let line = dynamic(0xdce1e7, 0x39424e)
    static let text = dynamic(0x202731, 0xedf3fb)
    static let dim = dynamic(0x55616f, 0xb1bfce)
    static let blue = dynamic(0x0965c9, 0x2875d7)
    static let ok = dynamic(0x147047, 0x6ee6ac)
    static let danger = dynamic(0xbb2525, 0xff9999)
    static let warning = dynamic(0x9a5b00, 0xf6c453)
    static let warningSoft = dynamic(0xfff6e5, 0x332714)
    static let warningBorder = dynamic(0xe6b450, 0x8f661d)
}

private final class HostSurface: NSView {
    var fill: NSColor { didSet { needsDisplay = true } }
    var border: NSColor? { didSet { needsDisplay = true } }
    var radius: CGFloat { didSet { needsDisplay = true } }

    init(frame: NSRect, fill: NSColor, border: NSColor? = nil, radius: CGFloat = 0) {
        self.fill = fill
        self.border = border
        self.radius = radius
        super.init(frame: frame)
        wantsLayer = true
    }
    required init?(coder: NSCoder) { nil }
    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        guard let layer else { return }
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer.backgroundColor = fill.cgColor
            layer.cornerRadius = radius
            if let border {
                layer.borderColor = border.cgColor
                layer.borderWidth = 1
            } else {
                layer.borderWidth = 0
            }
        }
    }
}

final class HostPanel: NSObject, NSWindowDelegate {
    let window = NSWindow(contentRect: NSMakeRect(0, 0, 510, 646),
                          styleMask: [.titled, .closable], backing: .buffered, defer: false)
    private let defaults = UserDefaults.standard
    private let returnAudio = NSPopUpButton()
    private let access = NSPopUpButton()
    private let configure = NSButton(title: "Definir senha…", target: nil, action: nil)
    private var temporary = ""
    private var guest: Bool { access.indexOfSelectedItem > 0 }
    private var fixed: Bool { access.indexOfSelectedItem == 2 }
    private var userInitiatedHost = false
    private var activeStream = false
    private var settingsVisible = false
    private var pinRequestPending = false
    private var hostPasswordSet = false
    private var restartingIdle = false
    private var savedReturnAudioName: String?

    private var keyQuery: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "local.stream.guest.v1", kSecAttrAccount as String: "viewer"]
    }
    private func savedPassword() -> String? {
        var q = keyQuery
        q[kSecReturnData as String] = true
        var value: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &value) == errSecSuccess, let data = value as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }
    @objc private func setPassword() {
        let alert = NSAlert()
        alert.messageText = "Senha permanente do host"
        alert.informativeText = "Use de 4 a 128 caracteres sem espaços nas pontas. Novos clientes podem digitar esta senha na primeira conexão para parear automaticamente sem precisar do PIN."
        let field = NSSecureTextField(frame: NSMakeRect(0, 0, 320, 26))
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle: "Salvar")
        alert.addButton(withTitle: "Cancelar")
        if hostPasswordSet {
            alert.addButton(withTitle: "Remover senha")
        }
        let choice = alert.runModal()
        if choice == .alertThirdButtonReturn {
            clearHostPassword()
            return
        }
        guard choice == .alertFirstButtonReturn else { return }
        let pw = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (4...128).contains(pw.utf8.count), !pw.utf8.contains(where: { $0 < 32 || $0 == 127 }) else {
            state.stringValue = "A senha deve ter de 4 a 128 caracteres sem espaços nas pontas."
            return
        }
        saveHostPassword(pw)
    }
    private func refreshHostPasswordStatus() {
        let p = Process(), output = Pipe()
        p.executableURL = executable
        p.arguments = ["host-password", "status"]
        p.environment = env
        p.standardOutput = output
        DispatchQueue.global().async {
            let isSet: Bool = {
                guard (try? p.run()) != nil else { return false }
                let data = output.fileHandleForReading.readDataToEndOfFile()
                p.waitUntilExit()
                return p.terminationStatus == 0 && String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines) == "set"
            }()
            DispatchQueue.main.async {
                self.hostPasswordSet = isSet
                self.refreshHostChrome()
            }
        }
    }
    private func saveHostPassword(_ password: String) {
        let p = Process(), input = Pipe()
        p.executableURL = executable
        p.arguments = ["host-password", "set"]
        p.environment = env
        p.standardInput = input
        DispatchQueue.global().async {
            do {
                try p.run()
                try input.fileHandleForWriting.write(contentsOf: Data((password + "\n").utf8))
                input.fileHandleForWriting.closeFile()
                p.waitUntilExit()
                let ok = p.terminationStatus == 0
                DispatchQueue.main.async {
                    if ok {
                        self.hostPasswordSet = true
                        self.state.stringValue = "Senha permanente salva. Já ativa para novas conexões."
                    } else {
                        self.state.stringValue = "Não foi possível salvar a senha nas Chaves."
                    }
                    self.refreshHostChrome()
                }
            } catch {
                DispatchQueue.main.async {
                    self.state.stringValue = "Falha ao salvar a senha: " + error.localizedDescription
                }
            }
        }
    }
    @objc private func clearHostPassword() {
        let p = Process()
        p.executableURL = executable
        p.arguments = ["host-password", "clear"]
        p.environment = env
        DispatchQueue.global().async {
            let ok: Bool = {
                guard (try? p.run()) != nil else { return false }
                p.waitUntilExit()
                return p.terminationStatus == 0
            }()
            DispatchQueue.main.async {
                if ok {
                    self.hostPasswordSet = false
                    self.state.stringValue = "Senha permanente removida."
                } else {
                    self.state.stringValue = "Não foi possível remover a senha."
                }
                self.refreshHostChrome()
            }
        }
    }
    private func rotate() {
        let alphabet = Array("ABCDEFGHJKLMNPQRSTUVWXYZ23456789")
        temporary = String((0..<12).map { _ in alphabet.randomElement()! })
        try? pipe?.write(contentsOf: Data((temporary + "\n").utf8))
    }

    struct PermissionWatch {
        let control: Bool
        private var hadCapture = false
        private var hadInput = false

        init(control: Bool) { self.control = control }

        mutating func check(capture: Bool, input: Bool) -> String? {
            if hadCapture && !capture { return "Gravação de Tela" }
            if control && hadInput && !input { return "Acessibilidade" }
            hadCapture = capture
            hadInput = input
            return nil
        }
    }

    struct PermissionStatus: Equatable {
        let capture: Bool
        let input: Bool
        var allGranted: Bool { capture && input }
        var missingNames: [String] {
            var list: [String] = []
            if !capture { list.append("Gravação de Tela") }
            if !input { list.append("Acessibilidade") }
            return list
        }
    }

    static let screenCaptureSettingsURL = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")!
    static let accessibilitySettingsURL = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")!
    var permissionProvider: () -> (capture: Bool, input: Bool) = { (CGPreflightScreenCaptureAccess(), AXIsProcessTrusted()) }
    var openSettingsURL: (URL) -> Bool = { NSWorkspace.shared.open($0) }
    private(set) var permissionStatus = PermissionStatus(capture: true, input: true)
    var hasMissingPermissions: Bool { !permissionStatus.allGranted }

    private var permissionTimer: Timer?
    private var permissionWatch = PermissionWatch(control: false)
    private var activeObserver: NSObjectProtocol?

    deinit {
        if let activeObserver { NotificationCenter.default.removeObserver(activeObserver) }
    }

    private func openSettings(_ url: URL) {
        if !openSettingsURL(url) {
            state.stringValue = "Abra Ajustes do Sistema e escolha Privacidade e Segurança."
        }
    }

    @objc func openScreenCaptureSettings() {
        openSettings(Self.screenCaptureSettingsURL)
    }

    @objc func openAccessibilitySettings() {
        openSettings(Self.accessibilitySettingsURL)
    }

    func refreshPermissionStatus() {
        let snap = permissionProvider()
        permissionStatus = PermissionStatus(capture: snap.capture, input: snap.input)
        let missing = permissionStatus.missingNames
        if !missing.isEmpty {
            if missing.count == 2 {
                permTitle.stringValue = "⚠ Permissões pendentes: Gravação de Tela e Acessibilidade"
                permDetail.stringValue = "Sem elas não é possível transmitir a tela nem controlar este Mac."
                permScreenBtn.title = "Gravação de Tela →"
                permAccessBtn.title = "Acessibilidade →"
            } else if !permissionStatus.capture {
                permTitle.stringValue = "⚠ Permissão pendente: Gravação de Tela"
                permDetail.stringValue = "Necessária para transmitir a tela deste Mac."
                permScreenBtn.title = "Abrir Gravação de Tela →"
            } else {
                permTitle.stringValue = "⚠ Permissão pendente: Acessibilidade"
                permDetail.stringValue = "Necessária para controle remoto de mouse e teclado."
                permAccessBtn.title = "Abrir Acessibilidade →"
            }
        }
        applyMainLayout()
        applyVisibility()
        onStatusChanged?()
    }

    @objc private func checkPermissions() {
        let snap = permissionProvider()
        if snap.capture != permissionStatus.capture || snap.input != permissionStatus.input {
            refreshPermissionStatus()
        }
        guard let lost = permissionWatch.check(capture: snap.capture, input: snap.input) else { return }
        stop()
        state.stringValue = "Compartilhamento interrompido. Abra Permissões e reative " + lost + "."
    }

    static func permissionReport(capture: Bool, input: Bool) -> String {
        let video = capture ? "Gravação de Tela disponível." :
            "Gravação de Tela sem autorização confirmada. Para transmitir uma tela ou um aplicativo, permita a captura para o Stream."
        let control = input ? "Acessibilidade disponível." :
            "Acessibilidade sem autorização confirmada. Para controlar um aplicativo em primeiro plano, permita o acesso para o Stream. Somente visualizar dispensa essa permissão."
        return [video, control, "Após alterar uma permissão, reabra o Stream se o macOS pedir."].joined(separator: "\n\n")
    }
    @objc private func showPermissions() {
        guard activeWindow.attachedSheet == nil else { return }
        let alert = NSAlert()
        alert.messageText = "Permissões deste Mac"
        alert.informativeText = Self.permissionReport(capture: CGPreflightScreenCaptureAccess(), input: AXIsProcessTrusted())
        alert.addButton(withTitle: "Fechar")
        alert.addButton(withTitle: "Gravação de Tela")
        alert.addButton(withTitle: "Acessibilidade")
        alert.beginSheetModal(for: activeWindow) { [weak self] choice in
            let url: URL
            switch choice {
            case .alertSecondButtonReturn: url = Self.screenCaptureSettingsURL
            case .alertThirdButtonReturn: url = Self.accessibilitySettingsURL
            default: return
            }
            self?.openSettings(url)
        }
    }

    private(set) var localIPs: [String] = []
    private var primaryIP: String { localIPs.first ?? "127.0.0.1" }
    private let ipListField = NSTextField(wrappingLabelWithString: "127.0.0.1")
    private let copyIPButton = NSButton(title: "Copiar IP", target: nil, action: nil)
    private let target = NSPopUpButton()
    private let text = NSButton(checkboxWithTitle: "Clipboard (texto, imagens, arquivos)", target: nil, action: nil)
    private let send = NSButton(title: "Enviar texto", target: nil, action: nil)
    private let receive = NSButton(title: "Ver texto", target: nil, action: nil)
    private var nonce: String?
    private var incoming: String?
    private let sound = NSButton(checkboxWithTitle: "Enviar áudio do sistema", target: nil, action: nil)
    private let autoListen = NSButton(checkboxWithTitle: "Receber conexões ao abrir o app", target: nil, action: nil)
    private let defaultGrantControl = NSButton(checkboxWithTitle: "Controle completo por padrão ao parear", target: nil, action: nil)
    private let state = NSTextField(wrappingLabelWithString: "")
    private let code = NSTextField(labelWithString: "")
    private let start = NSButton(title: "Retomar", target: nil, action: nil)
    private let revoke = NSButton(title: "Revogar", target: nil, action: nil)
    private let caption = NSTextField(wrappingLabelWithString: "A tela inteira será transmitida, salvo se limitar a imagem ao aplicativo. Controle apenas em primeiro plano.")
    private let allowControl = NSButton(checkboxWithTitle: "Registrar este aparelho com controle", target: nil, action: nil)
    private var requestDeadline: DispatchTime?
    private let approve = NSButton(title: "Registrar", target: nil, action: nil)
    private let deny = NSButton(title: "Recusar", target: nil, action: nil)
    private var service: NetService?
    private var process: Process?
    private var pipe: FileHandle?
    private var application: NSRunningApplication?
    private var fullDesktopControl = false
    private let writeQueue = DispatchQueue(label: "stream.host.commands")
    private let library = NSButton(title: "Escolher apps…", target: nil, action: nil)
    private let camera = NSButton(checkboxWithTitle: "Prévia da câmera", target: nil, action: nil)
    private let webcamPopup = NSPopUpButton()
    private let allowVirtualDisplay = NSButton(checkboxWithTitle: "Permitir que clientes criem Monitor Virtual (CGVirtualDisplay)", target: nil, action: nil)
    private let defaultGrantPopup = NSPopUpButton()
    private let virtualDisplayBadge = NSTextField(labelWithString: "● Nativo do macOS disponível")
    private let preview = NSImageView()
    private var expiration: Timer?
    private var urls: [URL] = []
    private let rename = NSButton(title: "Nome", target: nil, action: nil)
    private let devices = NSPopUpButton()
    static let permControl: UInt32 = 1 << 0
    static let permClipboard: UInt32 = 1 << 1
    static let permMicrophone: UInt32 = 1 << 2
    static let permWebcam: UInt32 = 1 << 3
    static let permDisplay: UInt32 = 1 << 4
    static let permApps: UInt32 = 1 << 5
    static let permAll: UInt32 = 0x3f
    let permCtrlBtn = NSButton(checkboxWithTitle: "Controle", target: nil, action: nil)
    let permMicBtn = NSButton(checkboxWithTitle: "Mic", target: nil, action: nil)
    let permCamBtn = NSButton(checkboxWithTitle: "Webcam", target: nil, action: nil)
    let permClipBtn = NSButton(checkboxWithTitle: "Clipboard", target: nil, action: nil)
    let permDispBtn = NSButton(checkboxWithTitle: "Monitor Virtual", target: nil, action: nil)
    let permAppsBtn = NSButton(checkboxWithTitle: "Apps", target: nil, action: nil)
    private var peerPermButtons: [(NSButton, UInt32)] {
        [
            (permCtrlBtn, Self.permControl),
            (permMicBtn, Self.permMicrophone),
            (permCamBtn, Self.permWebcam),
            (permClipBtn, Self.permClipboard),
            (permDispBtn, Self.permDisplay),
            (permAppsBtn, Self.permApps)
        ]
    }
    static func parsePerms(_ raw: String?, profile: String?) -> UInt32 {
        if let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty {
            let clean = raw.lowercased().hasPrefix("0x") ? String(raw.dropFirst(2)) : raw
            if let v = UInt32(clean, radix: 16), (v & ~permAll) == 0 {
                return v
            }
        }
        return profile == "View" ? 0 : permAll
    }
    private let pinTitle = NSTextField(labelWithString: "")
    private let pinHint = NSTextField(labelWithString: "Digite o PIN de 4 dígitos exibido na tela do cliente.")
    private let pinField = NSTextField()
    private let pinAllowControl = NSButton(checkboxWithTitle: "Controle completo", target: nil, action: nil)
    private let pinConfirm = NSButton(title: "Conectar", target: nil, action: nil)
    private let pinDeny = NSButton(title: "Recusar", target: nil, action: nil)

    private let hostPwTitle = NSTextField(labelWithString: "Senha permanente do host")
    private let hostPwBadge = NSTextField(labelWithString: "Desativada")
    private let hostPwHint = NSTextField(wrappingLabelWithString: "Permite que novos clientes pareiem sozinhos na primeira conexão, sem digitar PIN.")
    private let setHostPwBtn = NSButton(title: "Definir senha…", target: nil, action: nil)
    private let clearHostPwBtn = NSButton(title: "Remover", target: nil, action: nil)

    private let hostBadge = NSTextField(labelWithString: "● Pausado")
    private let footerHint = NSTextField(labelWithString: "Todos os IPs · UDP 4343")
    private let settingsNote = NSTextField(wrappingLabelWithString: "As alterações são salvas automaticamente e aplicadas enquanto nenhuma sessão estiver ativa.")
    private var statusCard: HostSurface?
    private var topStatusCardRef: HostSurface?
    private var statusTitleRef: NSTextField?
    private var pairedCardRef: HostSurface?
    private var pairedTitleRef: NSTextField?
    private let permBannerCard = HostSurface(frame: NSMakeRect(20, 496, 470, 84), fill: HostTheme.warningSoft, border: HostTheme.warningBorder, radius: 9)
    private let permTitle = NSTextField(labelWithString: "")
    private let permDetail = NSTextField(labelWithString: "")
    let permScreenBtn = NSButton(title: "Gravação de Tela →", target: nil, action: nil)
    let permAccessBtn = NSButton(title: "Acessibilidade →", target: nil, action: nil)
    private var permBannerViews: [NSView] = []
    private var mainViews: [NSView] = []
    private var settingsViews: [NSView] = []
    private var settingsHostView = NSView(frame: NSMakeRect(0, 0, 560, 490))
    private var pinViews: [NSView] = []
    private var pwViews: [NSView] = []
    private var pwCardRef: HostSurface?

    private func aliasKey(_ row: [String: String]) -> String {
        "device-name." + (row["id"] ?? "") + "." + (row["revision"] ?? "")
    }
    @objc private func renameDevice() {
        guard rosterReady, let row = devices.selectedItem?.representedObject as? [String: String] else { return }
        let version = refreshID
        let alert = NSAlert()
        alert.messageText = "Nome local do aparelho"
        alert.informativeText = "O nome aparece só neste Mac. Apague o texto para restaurar o identificador."
        let field = NSTextField(frame: NSMakeRect(0, 0, 280, 26))
        let key = aliasKey(row)
        field.stringValue = UserDefaults.standard.string(forKey: key) ?? ""
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle: "Salvar")
        alert.addButton(withTitle: "Cancelar")
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        guard stillSelected(row, version) else { return }
        let name = String(field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).prefix(24))
        if name.isEmpty { UserDefaults.standard.removeObject(forKey: key) }
        else { UserDefaults.standard.set(name, forKey: key) }
        refresh()
    }
    @objc private func copyIP() {
        let ip = primaryIP
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(ip, forType: .string)
        state.stringValue = "IP \(ip) copiado (qualquer IP listado acima funciona)."
    }

    private func refreshLocalIPs() {
        var v4Lan: [String] = []
        var v4Cgnat: [String] = []
        var v6Ula = Set<String>()
        var list: UnsafeMutablePointer<ifaddrs>?
        if getifaddrs(&list) == 0 {
            defer { freeifaddrs(list) }
            var item = list
            while let entry = item?.pointee {
                item = entry.ifa_next
                guard let addr = entry.ifa_addr, addr.pointee.sa_family == AF_INET || addr.pointee.sa_family == AF_INET6,
                      entry.ifa_flags & UInt32(IFF_UP) != 0 else { continue }
                var buf = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                guard getnameinfo(addr, socklen_t(addr.pointee.sa_len), &buf, socklen_t(buf.count), nil, 0, NI_NUMERICHOST) == 0 else { continue }
                let value = String(cString: buf)
                guard let host = StreamAddress(value), host.isLocal, !host.isLoopback else { continue }
                if host.isV6 {
                    v6Ula.insert(host.host)
                } else if host.host.hasPrefix("100.") {
                    if !v4Cgnat.contains(host.host) { v4Cgnat.append(host.host) }
                } else if !v4Lan.contains(host.host) {
                    v4Lan.append(host.host)
                }
            }
        }
        let found = v4Lan + v4Cgnat + v6Ula.sorted()
        localIPs = found.isEmpty ? ["127.0.0.1"] : found
        ipListField.stringValue = localIPs.joined(separator: "  ·  ")
    }

    private let display = NSPopUpButton()
    static let maxBitrateOptions: [(title: String, kbps: Int)] = [
        ("Sem limite (até 500 Mbps)", 0),
        ("150 Mbps", 150000),
        ("50 Mbps", 50000),
        ("25 Mbps", 25000),
        ("12 Mbps", 12000)
    ]
    private let maxBitrate = NSPopUpButton()
    private let adjustment = NSTextField(wrappingLabelWithString: "")
    private var sessionTarget: Int?
    private var sessionMaxKbps: Int = 100_000

    private var adjustingSession = false

    private func applyStatusTextLayout() {
        let compact = hasMissingPermissions
        if adjustingSession {
            if compact {
                caption.frame = NSMakeRect(34, 148, 442, 34)
                allowControl.frame = NSMakeRect(34, 150, 442, 26)
                state.frame = NSMakeRect(34, 108, 442, 36)
                adjustment.frame = NSMakeRect(34, 68, 442, 36)
            } else {
                caption.frame = NSMakeRect(34, 200, 442, 38)
                allowControl.frame = NSMakeRect(34, 196, 442, 28)
                state.frame = NSMakeRect(34, 152, 442, 42)
                adjustment.frame = NSMakeRect(34, 108, 442, 40)
            }
        } else {
            if compact {
                caption.frame = NSMakeRect(34, 144, 442, 38)
                allowControl.frame = NSMakeRect(34, 148, 442, 26)
                state.frame = NSMakeRect(34, 84, 442, 54)
                adjustment.frame = NSMakeRect(34, 68, 442, 36)
            } else {
                caption.frame = NSMakeRect(34, 188, 442, 50)
                allowControl.frame = NSMakeRect(34, 196, 442, 28)
                state.frame = NSMakeRect(34, 118, 442, 66)
                adjustment.frame = NSMakeRect(34, 108, 442, 40)
            }
        }
    }

    private func applyMainLayout() {
        if hasMissingPermissions {
            permBannerCard.frame = NSMakeRect(20, 502, 470, 76)
            permTitle.frame = NSMakeRect(34, 554, 442, 18)
            permDetail.frame = NSMakeRect(34, 536, 442, 16)
            if !permissionStatus.capture && !permissionStatus.input {
                permScreenBtn.frame = NSMakeRect(34, 507, 186, 24)
                permAccessBtn.frame = NSMakeRect(228, 507, 170, 24)
            } else if !permissionStatus.capture {
                permScreenBtn.frame = NSMakeRect(34, 507, 210, 24)
            } else {
                permAccessBtn.frame = NSMakeRect(34, 507, 200, 24)
            }
            topStatusCardRef?.frame = NSMakeRect(20, 426, 470, 68)
            statusTitleRef?.frame = NSMakeRect(34, 470, 280, 16)
            hostBadge.frame = NSMakeRect(316, 470, 158, 16)
            ipListField.frame = NSMakeRect(34, 432, 320, 34)
            copyIPButton.frame = NSMakeRect(362, 435, 112, 28)

            let base: CGFloat = 330
            pwCardRef?.frame = NSMakeRect(20, base, 470, 88)
            hostPwTitle.frame = NSMakeRect(34, base + 64, 290, 16)
            hostPwBadge.frame = NSMakeRect(336, base + 64, 138, 16)
            hostPwHint.frame = NSMakeRect(34, base + 36, 442, 24)
            setHostPwBtn.frame = NSMakeRect(34, base + 6, 160, 26)
            clearHostPwBtn.frame = NSMakeRect(202, base + 6, 106, 26)
            pinTitle.frame = NSMakeRect(34, base + 64, 442, 16)
            pinHint.frame = NSMakeRect(34, base + 44, 442, 16)
            pinField.frame = NSMakeRect(34, base + 7, 106, 30)
            pinAllowControl.frame = NSMakeRect(150, base + 11, 136, 22)
            pinDeny.frame = NSMakeRect(290, base + 9, 88, 28)
            pinConfirm.frame = NSMakeRect(384, base + 9, 92, 28)

            pairedCardRef?.frame = NSMakeRect(20, 198, 470, 124)
            pairedTitleRef?.frame = NSMakeRect(34, 298, 300, 18)
            devices.frame = NSMakeRect(32, 264, 254, 26)
            rename.frame = NSMakeRect(294, 263, 82, 28)
            revoke.frame = NSMakeRect(382, 263, 94, 28)
            permCtrlBtn.frame = NSMakeRect(34, 232, 136, 22)
            permMicBtn.frame = NSMakeRect(178, 232, 136, 22)
            permCamBtn.frame = NSMakeRect(322, 232, 146, 22)
            permClipBtn.frame = NSMakeRect(34, 206, 136, 22)
            permDispBtn.frame = NSMakeRect(178, 206, 136, 22)
            permAppsBtn.frame = NSMakeRect(322, 206, 146, 22)

            statusCard?.frame = NSMakeRect(20, 64, 470, 126)
        } else {
            topStatusCardRef?.frame = NSMakeRect(20, 502, 470, 76)
            statusTitleRef?.frame = NSMakeRect(34, 552, 280, 18)
            hostBadge.frame = NSMakeRect(316, 552, 158, 18)
            ipListField.frame = NSMakeRect(34, 512, 320, 34)
            copyIPButton.frame = NSMakeRect(362, 515, 112, 28)

            let base: CGFloat = 400
            pwCardRef?.frame = NSMakeRect(20, base, 470, 94)
            hostPwTitle.frame = NSMakeRect(34, base + 68, 290, 18)
            hostPwBadge.frame = NSMakeRect(336, base + 68, 138, 18)
            hostPwHint.frame = NSMakeRect(34, base + 38, 442, 26)
            setHostPwBtn.frame = NSMakeRect(34, base + 8, 160, 26)
            clearHostPwBtn.frame = NSMakeRect(202, base + 8, 106, 26)
            pinTitle.frame = NSMakeRect(34, base + 68, 442, 18)
            pinHint.frame = NSMakeRect(34, base + 46, 442, 16)
            pinField.frame = NSMakeRect(34, base + 8, 106, 32)
            pinAllowControl.frame = NSMakeRect(150, base + 13, 136, 22)
            pinDeny.frame = NSMakeRect(290, base + 10, 88, 28)
            pinConfirm.frame = NSMakeRect(384, base + 10, 92, 28)

            pairedCardRef?.frame = NSMakeRect(20, 260, 470, 132)
            pairedTitleRef?.frame = NSMakeRect(34, 366, 300, 18)
            devices.frame = NSMakeRect(32, 330, 254, 28)
            rename.frame = NSMakeRect(294, 329, 82, 30)
            revoke.frame = NSMakeRect(382, 329, 94, 30)
            permCtrlBtn.frame = NSMakeRect(34, 296, 136, 22)
            permMicBtn.frame = NSMakeRect(178, 296, 136, 22)
            permCamBtn.frame = NSMakeRect(322, 296, 146, 22)
            permClipBtn.frame = NSMakeRect(34, 270, 136, 22)
            permDispBtn.frame = NSMakeRect(178, 270, 136, 22)
            permAppsBtn.frame = NSMakeRect(322, 270, 146, 22)

            statusCard?.frame = NSMakeRect(20, 66, 470, 186)
        }
        applyStatusTextLayout()
    }

    private func resetAdjustment(active: Bool = false) {
        sessionTarget = active ? 12000 : nil
        sessionMaxKbps = active ? 12000 : 100_000
        adjustingSession = false
        adjustment.isHidden = true
        adjustment.stringValue = ""
        applyStatusTextLayout()
    }

    private func showAdjustment(_ line: String) {
        let parts = line.split(separator: " ", maxSplits: 2)
        guard let old = sessionTarget, parts.count == 3,
              let next = Int(parts[1]), (500...sessionMaxKbps).contains(next) else { return }
        let reason: String
        switch parts[2] {
        case "perda ou fila persistente" where next < old:
            reason = "Redução por perda de pacotes ou fila persistente."
        case "seis amostras estáveis" where next > old:
            reason = "Aumento após seis amostras estáveis."
        default: return
        }
        sessionTarget = next
        adjustingSession = true
        applyStatusTextLayout()
        adjustment.stringValue = "Meta de vídeo nesta sessão · \(old) → \(next) kbps\n" + reason
        adjustment.isHidden = false
    }

    private let isolate = NSButton(checkboxWithTitle: "Mostrar só o app selecionado", target: nil, action: nil)
    private var refreshID = UUID()
    private var rosterReady = false
    private let executable = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
    private var env: [String: String] {
        var e = ProcessInfo.processInfo.environment.filter { !$0.key.hasPrefix("STREAM_") }
        e["PATH"] = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"
        return e
    }

    func makeSettingsView() -> NSView {
        settingsHostView
    }
    func setSettingsVisible(_ visible: Bool) {
        settingsVisible = visible
        applyVisibility()
    }
    func focusPinField() {
        guard pinRequestPending, !settingsVisible else { return }
        activeWindow.makeFirstResponder(pinField)
    }
    private func applyVisibility() {
        for v in mainViews { v.isHidden = settingsVisible }
        for v in settingsViews { v.isHidden = !settingsVisible }
        let showPermBanner = !settingsVisible && hasMissingPermissions
        for v in permBannerViews { v.isHidden = !showPermBanner }
        permScreenBtn.isHidden = !showPermBanner || permissionStatus.capture
        permAccessBtn.isHidden = !showPermBanner || permissionStatus.input
        let showPin = !settingsVisible && pinRequestPending
        let showPw = !settingsVisible && !pinRequestPending
        for v in pinViews { v.isHidden = !showPin }
        for v in pwViews { v.isHidden = !showPw }
        pwCardRef?.isHidden = settingsVisible
        pwCardRef?.fill = showPin ? HostTheme.accentSoft : HostTheme.card
        pwCardRef?.border = showPin ? HostTheme.blue : HostTheme.line
        clearHostPwBtn.isHidden = !showPw || !hostPasswordSet
        if settingsVisible {
            statusCard?.isHidden = true
            caption.isHidden = true
            state.isHidden = true
            adjustment.isHidden = true
            preview.isHidden = true
            code.isHidden = true
            receive.isHidden = true
            send.isHidden = true
            approve.isHidden = true
            deny.isHidden = true
            allowControl.isHidden = true
        } else {
            statusCard?.isHidden = false
            let hasLegacy = !code.stringValue.isEmpty
            let canControl = fullDesktopControl || application?.isTerminated == false
            caption.isHidden = hasLegacy && canControl
            allowControl.isHidden = !(hasLegacy && canControl)
            state.isHidden = false
            adjustment.isHidden = adjustment.stringValue.isEmpty
            preview.isHidden = false
            code.isHidden = !hasLegacy
            approve.isHidden = !hasLegacy
            deny.isHidden = !hasLegacy
            receive.isHidden = incoming == nil
            send.isHidden = destination == nil
        }
    }

    private func refreshHostChrome() {
        footerHint.stringValue = "Todos os IPs · UDP 4343"
        let pairing = pinRequestPending || !code.stringValue.isEmpty
        statusCard?.fill = pairing ? HostTheme.accentSoft : HostTheme.soft
        statusCard?.border = pairing ? HostTheme.blue : HostTheme.line
        if pairing {
            hostBadge.stringValue = "● PIN pendente"
            hostBadge.textColor = HostTheme.blue
        } else if activeStream {
            hostBadge.stringValue = "● Em sessão"
            hostBadge.textColor = HostTheme.ok
        } else if process != nil {
            hostBadge.stringValue = "● Recebendo conexões"
            hostBadge.textColor = HostTheme.ok
        } else {
            hostBadge.stringValue = "● Pausado"
            hostBadge.textColor = HostTheme.dim
        }
        hostPwBadge.stringValue = hostPasswordSet ? "● Ativa" : "Desativada"
        hostPwBadge.textColor = hostPasswordSet ? HostTheme.ok : HostTheme.dim
        setHostPwBtn.title = hostPasswordSet ? "Alterar senha…" : "Definir senha…"
        start.title = process != nil ? "Pausar" : "Retomar"
        start.bezelColor = process != nil ? nil : HostTheme.blue
        applyVisibility()
        onStatusChanged?()
    }

    private weak var embeddedWindow: NSWindow?
    private var activeWindow: NSWindow { embeddedWindow ?? window }
    var onStatusChanged: (() -> Void)?
    var onOpenRequested: (() -> Void)?
    var onPinRequest: (() -> Void)?
    var isSharing: Bool { process != nil }
    var hasPendingRequest: Bool { pinRequestPending || !code.stringValue.isEmpty }

    private func loadPersistedSettings() {
        autoListen.state = (defaults.object(forKey: "host.autoListen") as? Bool ?? true) ? .on : .off
        let grantCtrl = defaults.object(forKey: "host.defaultGrantControl") as? Bool ?? true
        defaultGrantControl.state = grantCtrl ? .on : .off
        defaultGrantPopup.selectItem(at: grantCtrl ? 0 : 1)
        allowVirtualDisplay.state = (defaults.object(forKey: "host.allowVirtualDisplay") as? Bool ?? true) ? .on : .off
        sound.state = (defaults.object(forKey: "host.audio") as? Bool ?? true) ? .on : .off
        text.state = defaults.bool(forKey: "host.clipboard") ? .on : .off
        let camOn = defaults.bool(forKey: "host.camera")
        camera.state = camOn ? .on : .off
        webcamPopup.selectItem(at: camOn ? 1 : 0)
        isolate.state = defaults.bool(forKey: "host.isolate") ? .on : .off
        let mIdx = defaults.integer(forKey: "host.maxBitrate")
        if mIdx >= 0 && mIdx < maxBitrate.numberOfItems { maxBitrate.selectItem(at: mIdx) }
        savedReturnAudioName = defaults.string(forKey: "host.returnAudio")
    }
    private func savePersistedSettings() {
        defaults.set(autoListen.state == .on, forKey: "host.autoListen")
        defaults.set(defaultGrantControl.state == .on, forKey: "host.defaultGrantControl")
        defaults.set(allowVirtualDisplay.state == .on, forKey: "host.allowVirtualDisplay")
        defaults.set(sound.state == .on, forKey: "host.audio")
        defaults.set(text.state == .on, forKey: "host.clipboard")
        defaults.set(camera.state == .on, forKey: "host.camera")
        defaults.set(isolate.state == .on, forKey: "host.isolate")
        defaults.set(maxBitrate.indexOfSelectedItem, forKey: "host.maxBitrate")
        if let name = returnAudio.selectedItem?.representedObject as? String {
            savedReturnAudioName = name
            defaults.set(name, forKey: "host.returnAudio")
        } else {
            savedReturnAudioName = nil
            defaults.removeObject(forKey: "host.returnAudio")
        }
    }

    override init() {
        super.init()
        window.isReleasedWhenClosed = false
        window.title = "Este Mac"
        window.delegate = self

        let root = window.contentView!
        let canvas = HostSurface(frame: root.bounds, fill: HostTheme.canvas)
        let topBarBg = HostSurface(frame: NSMakeRect(0, 588, 510, 58), fill: HostTheme.card)
        let topLine = HostSurface(frame: NSMakeRect(0, 588, 510, 1), fill: HostTheme.line)
        let footerBg = HostSurface(frame: NSMakeRect(0, 0, 510, 56), fill: HostTheme.card)
        let footerLine = HostSurface(frame: NSMakeRect(0, 55, 510, 1), fill: HostTheme.line)
        let sCard = HostSurface(frame: NSMakeRect(20, 66, 470, 190), fill: HostTheme.soft, border: HostTheme.line, radius: 9)
        statusCard = sCard
        for bg in [canvas, topBarBg, topLine, footerBg, footerLine, sCard] { root.addSubview(bg) }

        func label(_ text: String, size: CGFloat = 12, weight: NSFont.Weight = .regular, color: NSColor = HostTheme.dim) -> NSTextField {
            let field = NSTextField(labelWithString: text)
            field.font = .systemFont(ofSize: size, weight: weight)
            field.textColor = color
            field.lineBreakMode = .byTruncatingTail
            return field
        }

        // Header na linha y == 596 (limpo, sem "Criar sala…").
        let title = NSTextField(labelWithString: "Este Mac")
        title.font = .systemFont(ofSize: 20, weight: .semibold)
        title.textColor = HostTheme.text
        let permissions = NSButton(title: "Permissões…", target: self, action: #selector(showPermissions))
        permissions.toolTip = "Verificar Gravação de Tela e Acessibilidade"

        hostBadge.alignment = .right
        hostBadge.font = .systemFont(ofSize: 12, weight: .semibold)
        hostBadge.textColor = HostTheme.dim

        let vdispAvailable = NSClassFromString("CGVirtualDisplay") != nil
        virtualDisplayBadge.stringValue = vdispAvailable ? "● Nativo do macOS disponível" : "○ Indisponível"
        virtualDisplayBadge.textColor = vdispAvailable ? HostTheme.ok : HostTheme.dim
        virtualDisplayBadge.alignment = .right
        virtualDisplayBadge.font = .systemFont(ofSize: 11.5, weight: .semibold)
        allowVirtualDisplay.target = self; allowVirtualDisplay.action = #selector(updateOptions)

        defaultGrantPopup.addItems(withTitles: ["Controle completo", "Somente visualizar"])
        defaultGrantPopup.target = self; defaultGrantPopup.action = #selector(defaultGrantChanged)

        webcamPopup.addItems(withTitles: ["Desativada", "Prévia na janela do Host (160×90)"])
        webcamPopup.target = self; webcamPopup.action = #selector(webcamChanged)

        maxBitrate.addItems(withTitles: Self.maxBitrateOptions.map(\.title))
        maxBitrate.target = self; maxBitrate.action = #selector(updateOptions)
        display.target = self; display.action = #selector(updateOptions)
        ipListField.font = .monospacedSystemFont(ofSize: 12.5, weight: .medium)
        ipListField.textColor = HostTheme.text
        ipListField.isSelectable = true
        copyIPButton.target = self; copyIPButton.action = #selector(copyIP)
        // Legacy hidden popup kept wired for existing adaptive/text unit tests.
        access.addItems(withTitles: ["Aparelhos registrados", "Senha temporária · ver", "Senha permanente · ver"])
        access.target = self; access.action = #selector(updateOptions)
        access.isHidden = true
        configure.target = self; configure.action = #selector(setPassword)
        configure.isHidden = true
        target.target = self; target.action = #selector(updateOptions)
        isolate.target = self; isolate.action = #selector(updateOptions)
        sound.target = self; sound.action = #selector(updateOptions)
        text.target = self; text.action = #selector(updateOptions)
        camera.target = self; camera.action = #selector(updateOptions)
        camera.isHidden = true
        autoListen.target = self; autoListen.action = #selector(updateOptions)
        defaultGrantControl.target = self; defaultGrantControl.action = #selector(updateOptions)
        defaultGrantControl.isHidden = true
        devices.target = self; devices.action = #selector(selectedDeviceChanged)
        for (btn, _) in peerPermButtons {
            btn.controlSize = .small
            btn.font = .systemFont(ofSize: 11.5)
            btn.target = self
            btn.action = #selector(peerPermissionChanged)
            btn.isEnabled = false
        }
        allowVirtualDisplay.isHidden = true
        text.isHidden = true
        webcamPopup.isHidden = true

        caption.textColor = HostTheme.dim
        caption.font = .systemFont(ofSize: 12)
        state.textColor = HostTheme.text
        state.font = .systemFont(ofSize: 12.5, weight: .medium)
        adjustment.font = .systemFont(ofSize: 12, weight: .medium)
        adjustment.textColor = HostTheme.blue
        adjustment.setAccessibilityLabel("Ajuste automático de vídeo")
        adjustment.isHidden = true

        // Main Host cards
        permTitle.font = .systemFont(ofSize: 12.5, weight: .semibold)
        permTitle.textColor = HostTheme.warning
        permTitle.lineBreakMode = .byTruncatingTail
        permDetail.font = .systemFont(ofSize: 11.5)
        permDetail.textColor = HostTheme.dim
        permDetail.lineBreakMode = .byTruncatingTail
        permScreenBtn.controlSize = .small
        permScreenBtn.target = self; permScreenBtn.action = #selector(openScreenCaptureSettings)
        permAccessBtn.controlSize = .small
        permAccessBtn.target = self; permAccessBtn.action = #selector(openAccessibilitySettings)

        let topStatusCard = HostSurface(frame: NSMakeRect(20, 492, 470, 84), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        topStatusCardRef = topStatusCard
        let statusTitle = label("Endereços deste Mac · aceita qualquer IP", size: 13, weight: .semibold, color: HostTheme.text)
        statusTitleRef = statusTitle

        let middleCard = HostSurface(frame: NSMakeRect(20, 378, 470, 104), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        pwCardRef = middleCard
        hostPwTitle.font = .systemFont(ofSize: 13, weight: .semibold); hostPwTitle.textColor = HostTheme.text
        hostPwBadge.alignment = .right; hostPwBadge.font = .systemFont(ofSize: 11.5, weight: .semibold)
        hostPwHint.font = .systemFont(ofSize: 11.5); hostPwHint.textColor = HostTheme.dim
        setHostPwBtn.target = self; setHostPwBtn.action = #selector(setPassword)
        clearHostPwBtn.target = self; clearHostPwBtn.action = #selector(clearHostPassword)
        clearHostPwBtn.contentTintColor = HostTheme.danger

        pinTitle.font = .systemFont(ofSize: 13, weight: .semibold); pinTitle.textColor = HostTheme.blue
        pinHint.font = .systemFont(ofSize: 11.5); pinHint.textColor = HostTheme.dim
        pinField.font = .monospacedDigitSystemFont(ofSize: 18, weight: .semibold)
        pinField.placeholderString = "0000"
        pinField.alignment = .center
        pinField.target = self; pinField.action = #selector(confirmPin)
        pinAllowControl.state = .on
        pinConfirm.target = self; pinConfirm.action = #selector(confirmPin)
        pinConfirm.bezelColor = HostTheme.blue
        pinDeny.target = self; pinDeny.action = #selector(denyPin)
        pinDeny.contentTintColor = HostTheme.danger

        let pairedCard = HostSurface(frame: NSMakeRect(20, 266, 470, 102), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        pairedCardRef = pairedCard
        let pairedTitle = label("Dispositivos pareados", size: 13, weight: .semibold, color: HostTheme.text)
        pairedTitleRef = pairedTitle

        // Settings view (Configurações do Host — 3 cards claros em container próprio para a tela unificada de Config.)
        settingsHostView = NSView(frame: NSMakeRect(0, 0, 560, 496))
        let cardDisplay = HostSurface(frame: NSMakeRect(0, 344, 560, 146), fill: HostTheme.card, border: HostTheme.line, radius: 10)
        let cardDisplayTitle = label("Tela e Monitor", size: 13.5, weight: .semibold, color: HostTheme.text)
        let displayLbl = label("Monitor físico padrão:", size: 12, color: HostTheme.dim)
        let maxBitrateLbl = label("Limite de bitrate:", size: 12, color: HostTheme.dim)

        let cardAudio = HostSurface(frame: NSMakeRect(0, 206, 560, 126), fill: HostTheme.card, border: HostTheme.line, radius: 10)
        let cardAudioTitle = label("Hardware de Áudio e Webcam", size: 13.5, weight: .semibold, color: HostTheme.text)
        let voiceLbl = label("Saída da voz do cliente:", size: 12, color: HostTheme.dim)
        let perClientHint = NSTextField(wrappingLabelWithString: "Controle, Mic, Webcam, Clipboard, Monitor Virtual e Apps são configurados por cliente em Host → Dispositivos pareados (estilo Artemis).")
        perClientHint.font = .systemFont(ofSize: 11.5)
        perClientHint.textColor = HostTheme.dim

        let cardAccess = HostSurface(frame: NSMakeRect(0, 36, 560, 156), fill: HostTheme.card, border: HostTheme.line, radius: 10)
        let cardAccessTitle = label("Acesso e Aplicativo", size: 13.5, weight: .semibold, color: HostTheme.text)
        let grantLbl = label("Permissão padrão:", size: 12, color: HostTheme.dim)
        let scopeLbl = label("Escopo:", size: 12, color: HostTheme.dim)

        settingsNote.font = .systemFont(ofSize: 11.5)
        settingsNote.textColor = HostTheme.dim

        footerHint.font = .systemFont(ofSize: 12)
        footerHint.textColor = HostTheme.dim

        let fixedRows: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (title, 20, 596, 280, 30), (permissions, 336, 596, 154, 32),
            (adjustment, 34, 118, 442, 40), (caption, 34, 196, 442, 50), (allowControl, 34, 204, 442, 28),
            (state, 34, 124, 442, 68), (preview, 34, 74, 100, 56),
            (code, 34, 76, 196, 38), (receive, 230, 78, 118, 32), (send, 354, 78, 124, 32),
            (deny, 244, 78, 104, 32), (approve, 354, 78, 124, 32),
            (footerHint, 20, 18, 276, 20), (start, 304, 12, 186, 32),
            (access, 0, 0, 10, 10), (configure, 0, 0, 10, 10),
            (camera, 0, 0, 10, 10), (defaultGrantControl, 0, 0, 10, 10)
        ]
        let mainLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (topStatusCard, 20, 502, 470, 76), (statusTitle, 34, 552, 280, 18), (hostBadge, 316, 552, 158, 18),
            (ipListField, 34, 512, 320, 34), (copyIPButton, 362, 515, 112, 28),
            (pairedCard, 20, 260, 470, 132), (pairedTitle, 34, 366, 300, 18),
            (devices, 32, 330, 254, 28), (rename, 294, 329, 82, 30), (revoke, 382, 329, 94, 30),
            (permCtrlBtn, 34, 296, 136, 22), (permMicBtn, 178, 296, 136, 22), (permCamBtn, 322, 296, 146, 22),
            (permClipBtn, 34, 270, 136, 22), (permDispBtn, 178, 270, 136, 22), (permAppsBtn, 322, 270, 146, 22)
        ]
        let permLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (permBannerCard, 20, 496, 470, 84),
            (permTitle, 34, 554, 442, 18),
            (permDetail, 34, 534, 442, 16),
            (permScreenBtn, 34, 502, 186, 26),
            (permAccessBtn, 228, 502, 170, 26)
        ]
        let pwLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (hostPwTitle, 34, 456, 290, 18), (hostPwBadge, 336, 456, 138, 18),
            (hostPwHint, 34, 420, 442, 30),
            (setHostPwBtn, 34, 388, 160, 28), (clearHostPwBtn, 202, 388, 106, 28)
        ]
        let pinLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (pinTitle, 34, 456, 442, 18),
            (pinHint, 34, 434, 442, 16),
            (pinField, 34, 392, 106, 34),
            (pinAllowControl, 150, 398, 136, 22),
            (pinDeny, 290, 394, 88, 30),
            (pinConfirm, 384, 394, 92, 30)
        ]
        let settingsLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (cardDisplay, 0, 344, 560, 140),
            (cardDisplayTitle, 18, 456, 240, 20), (virtualDisplayBadge, 280, 457, 262, 18),
            (displayLbl, 18, 416, 150, 18), (display, 172, 410, 370, 26),
            (maxBitrateLbl, 18, 374, 150, 18), (maxBitrate, 172, 368, 370, 26),

            (cardAudio, 0, 206, 560, 126),
            (cardAudioTitle, 18, 304, 300, 20),
            (sound, 18, 276, 260, 22),
            (voiceLbl, 18, 244, 150, 18), (returnAudio, 172, 238, 370, 26),
            (perClientHint, 18, 212, 524, 26),

            (cardAccess, 0, 36, 560, 156),
            (cardAccessTitle, 18, 164, 250, 20), (autoListen, 268, 163, 274, 22),
            (grantLbl, 18, 124, 120, 18), (defaultGrantPopup, 142, 118, 170, 26),
            (library, 326, 116, 216, 28),
            (scopeLbl, 18, 86, 62, 18), (target, 82, 80, 460, 26),
            (isolate, 82, 52, 460, 22),

            (settingsNote, 4, 2, 552, 28)
        ]

        for (view, x, y, w, h) in fixedRows {
            view.frame = NSMakeRect(x, y, w, h)
            root.addSubview(view)
        }
        middleCard.frame = NSMakeRect(20, 378, 470, 104)
        root.addSubview(middleCard)
        for (view, x, y, w, h) in mainLayout {
            view.frame = NSMakeRect(x, y, w, h)
            root.addSubview(view)
            mainViews.append(view)
        }
        for (view, x, y, w, h) in permLayout {
            view.frame = NSMakeRect(x, y, w, h)
            root.addSubview(view)
            permBannerViews.append(view)
        }
        for (view, x, y, w, h) in pwLayout {
            view.frame = NSMakeRect(x, y, w, h)
            root.addSubview(view)
            pwViews.append(view)
        }
        for (view, x, y, w, h) in pinLayout {
            view.frame = NSMakeRect(x, y, w, h)
            root.addSubview(view)
            pinViews.append(view)
        }
        for (view, x, y, w, h) in settingsLayout {
            view.frame = NSMakeRect(x, y, w, h)
            settingsHostView.addSubview(view)
            settingsViews.append(view)
        }

        code.font = .monospacedDigitSystemFont(ofSize: 26, weight: .semibold)
        code.textColor = HostTheme.blue
        approve.bezelColor = HostTheme.blue
        for button in [start, revoke, approve, deny] { button.target = self }
        library.target = self; library.action = #selector(chooseApps)
        preview.imageScaling = .scaleProportionallyUpOrDown
        send.target = self; send.action = #selector(sendText)
        receive.target = self; receive.action = #selector(receiveText)
        start.action = #selector(toggle)
        revoke.action = #selector(remove)
        rename.target = self; rename.action = #selector(renameDevice)
        rename.isEnabled = false
        allowControl.toolTip = "O vínculo permite controlar o app escolhido no Mac também em sessões futuras. Para retirar esse acesso, revogue o vínculo."
        approve.action = #selector(answer(_:))
        deny.action = #selector(answer(_:))
        loadPersistedSettings()
        refreshLocalIPs()
        window.center()
        clear()
        refreshPermissionStatus()
        activeObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.refreshPermissionStatus()
            self?.refreshLocalIPs()
        }
    }

    @objc private func chooseApps() {
        if !urls.isEmpty {
            identities.removeAll(); urls = []
            library.title = "Escolher apps…"
            restartIfIdle()
            return
        }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.applicationBundle]
        panel.allowsMultipleSelection = true
        panel.directoryURL = URL(fileURLWithPath: "/Applications")
        panel.prompt = "Oferecer no cliente"
        guard panel.runModal() == .OK else { return }
        let apps = panel.urls.map { $0.resolvingSymlinksInPath() }
        let selected = apps.compactMap(AppIdentity.init)
        guard selected.count == apps.count, Set(apps).count == apps.count, apps.count <= 24, apps.allSatisfy({ $0.isFileURL && $0.pathExtension == "app" && Bundle(url: $0)?.executableURL != nil }),
              let bytes = try? JSONEncoder().encode(apps.map { $0.lastPathComponent }), bytes.count <= 4096 else {
            state.stringValue = "Escolha até 24 aplicativos locais."; return
        }
        identities = selected
        urls = apps
        library.title = "Remover apps (\(urls.count))"
        restartIfIdle()
    }

    struct AppInstance: Equatable {
        let pid: pid_t
        let launched: Date
    }
    struct AppState: Codable, Equatable {
        var v = 1
        let running: [Int]
        let owned: [Int]
        let result: String
        let index: Int
    }
    struct AppLibrary {
        private(set) var generation = UUID()
        var nonce: String? { didSet { generation = UUID() } }
        var owned = [Int: AppInstance]()
        struct Request: Equatable {
            let nonce: String
            let generation: UUID
            let index: Int
            let close: Bool
            let instance: AppInstance?
        }
        func request(_ byte: Int, count: Int, running: [Int: AppInstance]) -> Request? {
            guard let nonce, (0..<24).contains(byte) || (32..<56).contains(byte) else { return nil }
            let index = byte % 32
            guard index < count else { return nil }
            return Request(nonce: nonce, generation: generation, index: index, close: byte >= 32, instance: running[index])
        }
        func available(_ request: Request, running: [Int: AppInstance]) -> Bool {
            guard generation == request.generation, nonce == request.nonce, request.instance == running[request.index] else { return false }
            return !request.close || (request.instance != nil && owned[request.index] == request.instance)
        }
        func permits(_ request: Request, confirmed: Bool, running: [Int: AppInstance]) -> Bool {
            confirmed && available(request, running: running)
        }
        mutating func recordLaunch(_ instance: AppInstance, at index: Int, started: Date) -> Bool {
            guard (0..<24).contains(index), instance.launched >= started else { return false }
            owned[index] = instance
            return true
        }
        mutating func snapshot(_ running: [Int: AppInstance], result: String = "state", index: Int = -1) -> AppState {
            owned = owned.filter { (0..<24).contains($0.key) && running[$0.key] == $0.value }
            return AppState(running: running.keys.filter { (0..<24).contains($0) }.sorted(),
                            owned: owned.keys.sorted(), result: result, index: index)
        }
    }
    private struct AppIdentity: Equatable {
        let bundle: String
        let executable: URL
        let device: UInt64
        let inode: UInt64

        init?(_ url: URL) {
            guard url.resolvingSymlinksInPath() == url, let app = Bundle(url: url),
                  let id = app.bundleIdentifier, let file = app.executableURL?.resolvingSymlinksInPath(),
                  file.path.hasPrefix(url.path + "/"),
                  let attributes = try? FileManager.default.attributesOfItem(atPath: file.path),
                  let volume = attributes[.systemNumber] as? NSNumber,
                  let node = attributes[.systemFileNumber] as? NSNumber else { return nil }
            bundle = id; executable = file; device = volume.uint64Value; inode = node.uint64Value
        }
    }
    private var identities = [AppIdentity]()
    private var apps = AppLibrary()
    private var appTimer: Timer?
    private var appAlert: NSAlert?
    private var opening: UUID?
    private var closing: (index: Int, instance: AppInstance, deadline: TimeInterval, generation: UUID)?
    private var previousApps: AppState?

    private func identify(_ app: NSRunningApplication, _ index: Int) -> AppInstance? {
        guard identities.indices.contains(index), !app.isTerminated, app.processIdentifier > 0,
              app.bundleURL?.resolvingSymlinksInPath() == urls[index],
              app.bundleIdentifier == identities[index].bundle,
              app.executableURL?.resolvingSymlinksInPath() == identities[index].executable,
              let launched = app.launchDate else { return nil }
        return AppInstance(pid: app.processIdentifier, launched: launched)
    }
    private func runningApps() -> [Int: AppInstance] {
        let processes = NSWorkspace.shared.runningApplications
        var running = [Int: AppInstance]()
        for i in urls.indices {
            if let owned = apps.owned[i], let live = NSRunningApplication(processIdentifier: owned.pid),
               identify(live, i) == owned {
                running[i] = owned
                continue
            }
            for process in processes where process.bundleIdentifier == identities[i].bundle {
                guard let instance = identify(process, i) else { continue }
                running[i] = instance
                break
            }
        }
        return running
    }
    private func queueAppFrame(_ data: Data) {
        guard let nonce = apps.nonce, self.nonce == nonce, let pipe else { return }
        let line = Data("\(nonce) 16 \(data.base64EncodedString())\n".utf8)
        writeQueue.async { try? pipe.write(contentsOf: line) }
    }
    private func reportApps(_ result: String = "state", _ index: Int = -1) {
        guard apps.nonce != nil else { return }
        if result == "state", opening != nil, previousApps != nil { return }
        let running = runningApps()
        var snapshot = apps.snapshot(running, result: result, index: index)
        if result == "state", let pending = closing {
            if running[pending.index] != pending.instance {
                closing = nil
                if pending.generation == apps.generation {
                    snapshot = apps.snapshot(running, result: "closed", index: pending.index)
                }
            } else if ProcessInfo.processInfo.systemUptime >= pending.deadline {
                closing = nil
                if pending.generation == apps.generation {
                    snapshot = apps.snapshot(running, result: "failed", index: pending.index)
                }
            }
        }
        let current = apps.snapshot(running)
        guard snapshot.result != "state" || current != previousApps else { return }
        previousApps = current
        if let bytes = try? JSONEncoder().encode(snapshot) { queueAppFrame(bytes) }
    }
    private func endAppSession() {
        apps.nonce = nil
        appTimer?.invalidate(); appTimer = nil
        previousApps = nil
        let alert = appAlert
        appAlert = nil
        if let alert { activeWindow.endSheet(alert.window, returnCode: .cancel) }
    }
    private func requestApp(_ byte: Int) {
        guard libraryAllowed, apps.nonce == nonce, nonce != nil else { return }
        let running = runningApps()
        guard let request = apps.request(byte, count: urls.count, running: running) else { return }
        let i = request.index
        guard appAlert == nil, activeWindow.attachedSheet == nil, opening == nil, closing == nil else {
            reportApps("busy", i); return
        }
        guard apps.available(request, running: running),
              AppIdentity(urls[i]) == identities[i] else { reportApps("unavailable", i); return }
        let verb = request.close ? "Fechar" : (request.instance == nil ? "Abrir" : "Retomar")
        let alert = NSAlert()
        alert.messageText = verb + " " + urls[i].lastPathComponent + "?"
        alert.informativeText = urls[i].path + "\nO controle continua restrito ao aplicativo originalmente selecionado."
        alert.addButton(withTitle: "Recusar"); alert.addButton(withTitle: verb)
        let deadline = DispatchTime.now() + 30
        alert.informativeText += "\nO pedido expira em 30 segundos."
        appAlert = alert
        DispatchQueue.main.asyncAfter(deadline: deadline) { [weak self, weak alert] in
            guard let self, let alert, self.appAlert === alert else { return }
            self.activeWindow.endSheet(alert.window, returnCode: .cancel)
        }
        alert.beginSheetModal(for: activeWindow) { [weak self, weak alert] response in
            guard let self, let alert, self.appAlert === alert else { return }
            self.appAlert = nil
            self.performApp(request, confirmed: response == .alertSecondButtonReturn && DispatchTime.now() < deadline)
        }
    }
    private func performApp(_ request: AppLibrary.Request, confirmed: Bool) {
        let i = request.index
        guard apps.generation == request.generation, nonce == request.nonce, apps.nonce == nonce,
              process?.isRunning == true, libraryAllowed, opening == nil, closing == nil else { return }
        guard confirmed else { reportApps("denied", i); return }
        guard apps.permits(request, confirmed: confirmed, running: runningApps()),
              AppIdentity(urls[i]) == identities[i] else { reportApps("unavailable", i); return }
        if let expected = request.instance {
            guard let target = NSRunningApplication(processIdentifier: expected.pid),
                  identify(target, i) == expected else { reportApps("unavailable", i); return }
            if request.close {
                guard target.terminate() else { reportApps("failed", i); return }
                closing = (i, expected, ProcessInfo.processInfo.systemUptime + 30, request.generation)
                reportApps("closing", i)
            } else {
                reportApps(target.activate(options: []) ? "resumed" : "failed", i)
            }
            return
        }
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        configuration.promptsUserIfNeeded = false
        let ticket = UUID(), start = Date()
        opening = ticket
        DispatchQueue.main.asyncAfter(deadline: .now() + 30) { [weak self] in
            guard let self, self.opening == ticket else { return }
            self.opening = nil
            if self.apps.generation == request.generation { self.reportApps("failed", i) }
        }
        NSWorkspace.shared.openApplication(at: urls[i], configuration: configuration) { [weak self] app, error in
            DispatchQueue.main.async {
                guard let self, self.opening == ticket else { return }
                self.opening = nil
                guard self.apps.generation == request.generation, self.apps.nonce == request.nonce,
                      self.nonce == request.nonce, self.process?.isRunning == true, self.libraryAllowed else { return }
                guard error == nil, let app, let instance = self.identify(app, i),
                      AppIdentity(self.urls[i]) == self.identities[i],
                      self.apps.recordLaunch(instance, at: i, started: start) else {
                    self.reportApps("failed", i)
                    return
                }
                self.reportApps("opened", i)
            }
        }
    }
    private var libraryAllowed: Bool { application != nil && isolate.state == .off && !urls.isEmpty }
    private func showFrame(_ data: Data) {
        guard data.count == 57600, let provider = CGDataProvider(data: data as CFData),
              let image = CGImage(width: 160, height: 90, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: 640,
                                  space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: [.byteOrder32Little, CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue)],
                                  provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent) else { return }
        preview.image = NSImage(cgImage: image, size: NSSize(width: 160, height: 90))
        expiration?.invalidate()
        expiration = Timer.scheduledTimer(withTimeInterval: 1.5, repeats: false) { [weak self] _ in self?.preview.image = nil }
    }
    private final class TextChannel {
        let nonce: String
        let process: Process
        let pipe: FileHandle
        private let lock = NSLock()
        private var revoked = false
        init(_ nonce: String, _ process: Process, _ pipe: FileHandle) {
            self.nonce = nonce
            self.process = process
            self.pipe = pipe
        }
        func revoke() {
            lock.lock()
            revoked = true
            lock.unlock()
        }
        var active: Bool {
            lock.lock()
            defer { lock.unlock() }
            guard !revoked, process.isRunning else { return false }
            do { try pipe.write(contentsOf: Data()); return true }
            catch { return false }
        }
    }
    private var textChannel: TextChannel?
    private var destination: TextChannel? {
        guard !guest, text.state == .on, let channel = textChannel, channel.active,
              channel.nonce == nonce, channel.process === process, channel.pipe === pipe else { return nil }
        return channel
    }
    private static func validText(_ bytes: Data) -> Bool {
        (1...16384).contains(bytes.count) && !bytes.contains(0)
    }
    private func composeText(_ prompt: () -> String?) {
        guard let channel = destination, let draft = prompt(), destination === channel else { return }
        let bytes = Data(draft.utf8)
        guard Self.validText(bytes) else {
            state.stringValue = "Digite texto não vazio de até 16 KiB, sem caracteres NUL."
            return
        }
        let line = Data("\(channel.nonce) 1 \(bytes.base64EncodedString())\n".utf8)
        writeQueue.async { [weak self] in
            guard channel.active else { return }
            do { try channel.pipe.write(contentsOf: line) }
            catch {
                DispatchQueue.main.async { [weak self] in
                    if self?.destination === channel { self?.state.stringValue = "Não foi possível enviar o texto." }
                }
            }
        }
    }
    @objc private func sendText() { composeText(promptText) }
    private func promptText() -> String? {
        let alert = NSAlert()
        alert.messageText = "Enviar texto ao aparelho registrado?"
        alert.informativeText = "Cole ou digite até 16 KiB. O envio pode substituir o texto copiado no outro aparelho."
        let field = NSTextField(frame: NSMakeRect(0, 0, 300, 28))
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle: "Enviar"); alert.addButton(withTitle: "Cancelar")
        return alert.runModal() == .alertFirstButtonReturn ? field.stringValue : nil
    }
    private func reviewText(_ confirm: (String) -> Bool, copy: (String) -> Void) {
        guard let channel = destination, let incoming else { return }
        self.incoming = nil
        receive.isHidden = true
        guard confirm(incoming), destination === channel else { return }
        copy(incoming)
    }
    @objc private func receiveText() {
        reviewText(confirmCopy) { value in
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(value, forType: .string)
        }
    }
    private func confirmCopy(_ incoming: String) -> Bool {
        let alert = NSAlert()
        alert.messageText = "Substituir o texto copiado no Mac?"
        let scroll = NSScrollView(frame: NSMakeRect(0, 0, 320, 125))
        let preview = NSTextView(frame: scroll.bounds)
        preview.isEditable = false; preview.string = incoming
        scroll.documentView = preview; scroll.hasVerticalScroller = true
        alert.accessoryView = scroll
        alert.addButton(withTitle: "Copiar"); alert.addButton(withTitle: "Descartar")
        return alert.runModal() == .alertFirstButtonReturn
    }
    private func clear() {
        textChannel?.revoke()
        textChannel = nil
        endAppSession()
        nonce = nil; incoming = nil; expiration?.invalidate(); preview.image = nil
        send.isHidden = true; receive.isHidden = true
        requestDeadline = nil
        pinRequestPending = false
        pinField.stringValue = ""
        allowControl.state = .off
        allowControl.isHidden = true
        caption.isHidden = false
        code.stringValue = ""
        approve.isHidden = true; deny.isHidden = true
        refreshHostChrome()
    }

    private func restartIfIdle() {
        guard userInitiatedHost, process != nil, !activeStream, !pinRequestPending, code.stringValue.isEmpty, !restartingIdle else { return }
        restartingIdle = true
        stop()
        restartingIdle = false
        toggle()
    }

    @objc private func defaultGrantChanged() {
        defaultGrantControl.state = defaultGrantPopup.indexOfSelectedItem == 0 ? .on : .off
        updateOptions()
    }
    @objc private func webcamChanged() {
        camera.state = webcamPopup.indexOfSelectedItem == 1 ? .on : .off
        updateOptions()
    }
    @objc private func updateOptions() {
        let idle = !activeStream
        autoListen.isEnabled = true
        defaultGrantControl.isEnabled = true
        defaultGrantPopup.isEnabled = true
        allowVirtualDisplay.isEnabled = idle
        if guest { target.selectItem(at: 0); text.state = .off }
        text.isEnabled = idle && !guest
        target.isEnabled = idle && !guest
        let selected = target.selectedItem?.representedObject != nil
        if !selected { isolate.state = .off }
        isolate.isEnabled = idle && selected
        returnAudio.isEnabled = idle && returnAudio.numberOfItems > 1
        if returnAudio.indexOfSelectedItem > 0 { sound.state = .off }
        camera.isEnabled = idle && selected
        webcamPopup.isEnabled = idle && selected
        library.isEnabled = idle && selected && isolate.state == .off
        if !selected {
            camera.state = .off
            webcamPopup.selectItem(at: 0)
        }
        if isolate.state == .on { sound.state = .off }
        sound.isEnabled = idle && isolate.state == .off && returnAudio.indexOfSelectedItem <= 0
        display.isEnabled = idle
        maxBitrate.isEnabled = idle
        savePersistedSettings()
        refreshHostChrome()
        restartIfIdle()
    }

    func embed(in container: NSView, ownerWindow: NSWindow) {
        embeddedWindow = ownerWindow
        guard let source = window.contentView else { return }
        let width = container.bounds.width
        let height = container.bounds.height
        let topOffset = max(0, height - 646)
        let canvas = HostSurface(frame: container.bounds, fill: HostTheme.canvas)
        let topExt = HostSurface(frame: NSMakeRect(0, height - 58, width, 58), fill: HostTheme.card)
        let topLineExt = HostSurface(frame: NSMakeRect(0, height - 58, width, 1), fill: HostTheme.line)
        let footerExt = HostSurface(frame: NSMakeRect(0, 0, width, 56), fill: HostTheme.card)
        let footerLineExt = HostSurface(frame: NSMakeRect(0, 55, width, 1), fill: HostTheme.line)
        for bg in [canvas, topExt, topLineExt, footerExt, footerLineExt] { container.addSubview(bg) }
        let wrapper = NSView(frame: NSMakeRect(floor((width - 510) / 2), floor(topOffset / 2), 510, 646))
        for view in source.subviews {
            view.removeFromSuperview()
            wrapper.addSubview(view)
        }
        container.addSubview(wrapper)
    }

    func prepare() {
        refreshPermissionStatus()
        refreshLocalIPs()
        if process == nil {
            display.removeAllItems()
            for (n, screen) in NSScreen.screens.enumerated() {
                guard let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { continue }
                display.addItem(withTitle: "Tela " + String(n + 1) + " · " + screen.localizedName)
                display.lastItem?.representedObject = number
            }
            returnAudio.removeAllItems()
            returnAudio.addItem(withTitle: "Voz do aparelho · desligada")
            returnAudio.target = self; returnAudio.action = #selector(updateOptions)
            let desiredReturnAudio = savedReturnAudioName
            let outputs = Process(), buffer = Pipe()
            outputs.executableURL = executable; outputs.arguments = ["audio-outputs"]; outputs.standardOutput = buffer
            DispatchQueue.global().async {
                guard (try? outputs.run()) != nil else { return }
                let data = buffer.fileHandleForReading.readDataToEndOfFile()
                outputs.waitUntilExit()
                guard let names = try? JSONDecoder().decode([String].self, from: data) else { return }
                DispatchQueue.main.async {
                    if self.activeStream { return }
                    for name in names {
                        self.returnAudio.addItem(withTitle: "Voz do aparelho → " + name)
                        self.returnAudio.lastItem?.representedObject = name
                        if name == desiredReturnAudio {
                            self.returnAudio.select(self.returnAudio.lastItem)
                        }
                    }
                    if desiredReturnAudio == nil,
                       let autoItem = self.returnAudio.itemArray.dropFirst().first(where: { item in
                           let low = (item.representedObject as? String ?? "").lowercased()
                           return low.contains("blackhole") || low.contains("cable input") || low.contains("voicemeeter")
                       }) {
                        self.returnAudio.select(autoItem)
                    }
                    self.refreshHostChrome()
                }
            }
            target.removeAllItems()
            target.addItem(withTitle: "Desktop inteiro (controle completo)")
            target.lastItem?.representedObject = "desktop"
            target.addItem(withTitle: "Tela inteira (somente visualizar)")
            for app in NSWorkspace.shared.runningApplications where app.activationPolicy == .regular && app != NSRunningApplication.current {
                target.addItem(withTitle: "Controlar " + (app.localizedName ?? "aplicativo") + " (\(app.processIdentifier))")
                target.lastItem?.representedObject = app
            }
            state.stringValue = "Pronto para receber conexões automaticamente."
            refresh()
            refreshHostPasswordStatus()
        }
    }

    func startListeningIfIdle() {
        guard process == nil, autoListen.state == .on else { return }
        userInitiatedHost = true
        toggle()
    }

    func open() {
        if embeddedWindow != nil {
            prepare()
            onOpenRequested?()
            return
        }
        if window.attachedSheet != nil { window.makeKeyAndOrderFront(nil); return }
        prepare()
        window.makeKeyAndOrderFront(nil)
    }

    private func stillSelected(_ row: [String: String], _ version: UUID) -> Bool {
        rosterReady && refreshID == version && devices.selectedItem?.representedObject as? [String: String] == row
    }
    private func refresh() {
        let version = UUID()
        refreshID = version
        rosterReady = false
        devices.isEnabled = false
        revoke.isEnabled = false; rename.isEnabled = false
        refreshHostChrome()
        let p = Process(), output = Pipe()
        p.executableURL = executable; p.arguments = ["permissions"]; p.standardOutput = output
        DispatchQueue.global().async {
            let rows: [[String: String]]? = {
                guard (try? p.run()) != nil else { return nil }
                let data = output.fileHandleForReading.readDataToEndOfFile()
                p.waitUntilExit()
                guard p.terminationStatus == 0 else { return nil }
                return try? JSONDecoder().decode([[String: String]].self, from: data)
            }()
            DispatchQueue.main.async { self.applyRoster(rows, version: version) }
        }
    }
    private func applyRoster(_ rows: [[String: String]]?, version: UUID) {
        guard refreshID == version else { return }
        let old = (devices.selectedItem?.representedObject as? [String: String])?["id"]
        devices.removeAllItems()
        rosterReady = rows != nil
        var ids = Set<String>()
        for row in rows ?? [] {
            guard let id = row["id"], id == "mac-screen" || id.hasPrefix("mac-screen-") else { continue }
            guard id == "mac-screen" || id.range(of: "^mac-screen-[a-fA-F0-9]{16}$", options: .regularExpression) != nil,
                  let revision = row["revision"], revision.count == 64, revision.allSatisfy({ $0.isHexDigit }),
                  let profile = row["profile"], ["Desktop", "View", "Mouse"].contains(profile),
                  ids.insert(id).inserted else { rosterReady = false; break }
            let identifier = id == "mac-screen" ? "Principal" : String(id.suffix(6)).uppercased()
            let remoteName = row["name"].flatMap { $0.isEmpty ? nil : $0 }
            let name = UserDefaults.standard.string(forKey: aliasKey(row)).map { $0 + " · " + identifier }
                ?? remoteName ?? identifier
            let role = profile == "Desktop" ? "controle" : (profile == "Mouse" ? "mouse" : "visualizar")
            let title = role + " · " + name
            let label = devices.itemTitles.contains(title) ? title + " · " + id : title
            let item = NSMenuItem(title: label, action: nil, keyEquivalent: "")
            item.representedObject = row
            item.toolTip = id
            devices.menu?.addItem(item)
            if id == old { devices.select(item) }
        }
        if !rosterReady { devices.removeAllItems() }
        let available = devices.numberOfItems > 0
        devices.isEnabled = available
        revoke.isEnabled = available
        rename.isEnabled = available
        if !available { devices.addItem(withTitle: rosterReady ? "Nenhum dispositivo pareado" : "Registros indisponíveis") }
        devices.toolTip = rosterReady ? nil : "Confira as Chaves e reabra o painel para tentar novamente."
        syncPeerPermissionButtons()
        refreshHostChrome()
    }
    private func syncPeerPermissionButtons() {
        let row = rosterReady ? (devices.selectedItem?.representedObject as? [String: String]) : nil
        let mask = row.map { Self.parsePerms($0["perms"], profile: $0["profile"]) } ?? 0
        for (btn, bit) in peerPermButtons {
            btn.isEnabled = row != nil
            btn.state = (row != nil && (mask & bit) != 0) ? .on : .off
        }
    }
    @objc private func selectedDeviceChanged() {
        syncPeerPermissionButtons()
        updateOptions()
    }
    @objc private func peerPermissionChanged() {
        guard rosterReady, let row = devices.selectedItem?.representedObject as? [String: String],
              let id = row["id"], let revision = row["revision"] else { return }
        var mask: UInt32 = 0
        for (btn, bit) in peerPermButtons where btn.state == .on {
            mask |= bit
        }
        let hex = String(format: "0x%x", mask)
        var updated = row
        updated["perms"] = hex
        updated["profile"] = (mask & Self.permControl) != 0 ? "Desktop" : "View"
        devices.selectedItem?.representedObject = updated
        let p = Process()
        p.executableURL = executable
        p.arguments = ["set-peer-perms", id, revision, hex]
        DispatchQueue.global().async {
            do {
                try p.run()
                p.waitUntilExit()
                let ok = p.terminationStatus == 0
                DispatchQueue.main.async {
                    self.state.stringValue = ok ? "Permissões do dispositivo atualizadas." : "Não foi possível atualizar as permissões."
                    self.refresh()
                }
            } catch {
                DispatchQueue.main.async {
                    self.state.stringValue = error.localizedDescription
                    self.refresh()
                }
            }
        }
    }
    @objc private func remove() {
        guard rosterReady, let row = devices.selectedItem?.representedObject as? [String: String],
              let id = row["id"], let revision = row["revision"] else { return }
        let version = refreshID
        let alert = NSAlert()
        alert.messageText = "Revogar " + (devices.titleOfSelectedItem ?? "") + "?"
        alert.informativeText = "Apenas o registro \(id) será removido. Ele precisará parear novamente na próxima conexão."
        alert.addButton(withTitle: "Cancelar"); alert.addButton(withTitle: "Revogar")
        guard alert.runModal() == .alertSecondButtonReturn else { return }
        guard stillSelected(row, version) else {
            state.stringValue = "A lista mudou. Confira o aparelho e confirme a revogação novamente."
            return
        }
        let p = Process()
        p.executableURL = executable; p.arguments = ["revoke-peer", id, revision]
        do {
            try p.run(); p.waitUntilExit()
            if p.terminationStatus == 0 { UserDefaults.standard.removeObject(forKey: aliasKey(row)) }
            state.stringValue = p.terminationStatus == 0 ? "Acesso revogado." : "Não foi possível revogar. Confira as Chaves."
        } catch { state.stringValue = error.localizedDescription }
        refresh()
    }

    func windowWillClose(_ notification: Notification) { stop() }
    func stop() {
        resetAdjustment()
        permissionTimer?.invalidate()
        permissionTimer = nil
        service?.stop(); service = nil
        activeStream = false
        clear()
        SharingService.stop(process, commands: pipe)
        pipe = nil
        process = nil; temporary = ""
        refreshHostChrome()
        state.stringValue = "Host pausado. Clique em Retomar para receber conexões."
    }

    @objc private func confirmPin() {
        guard pinRequestPending, let pipe else { return }
        let digits = pinField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard digits.utf8.count == 4, digits.utf8.allSatisfy({ (48...57).contains($0) }) else {
            state.stringValue = "Digite os 4 dígitos exibidos na tela do cliente."
            return
        }
        let cmd = pinAllowControl.state == .on ? "pin" : "pin-view"
        let line = Data("\(cmd) \(digits)\n".utf8)
        pinRequestPending = false
        pinField.stringValue = ""
        refreshHostChrome()
        do {
            try pipe.write(contentsOf: line)
            state.stringValue = "Verificando PIN…"
        } catch {
            state.stringValue = "Falha ao responder ao pedido."
        }
    }

    @objc private func denyPin() {
        guard pinRequestPending, let pipe else { return }
        pinRequestPending = false
        pinField.stringValue = ""
        refreshHostChrome()
        do {
            try pipe.write(contentsOf: Data("pin-deny\n".utf8))
            state.stringValue = "Pareamento recusado."
        } catch {
            state.stringValue = "Falha ao recusar pedido."
        }
    }

    @objc private func answer(_ sender: NSButton) {
        guard let deadline = requestDeadline, !code.stringValue.isEmpty, let pipe else { return }
        let expired = DispatchTime.now() >= deadline
        let wantsControl = !allowControl.isHidden && allowControl.state == .on
        let unavailable = wantsControl && !fullDesktopControl && application?.isTerminated != false
        let decision = sender !== approve || expired || unavailable ? "deny" : (wantsControl ? "desktop" : "view")
        let line = Data("\(decision) \(code.stringValue)\n".utf8)
        clear()
        do { try pipe.write(contentsOf: line) }
        catch { state.stringValue = "Falha ao responder ao pedido. Tente registrar novamente."; return }
        if expired { state.stringValue = "O pedido expirou. Peça uma nova conexão." }
        else if unavailable { state.stringValue = "Aplicativo encerrado. Pedido recusado." }
        else if decision == "deny" { state.stringValue = "Pedido recusado." }
        else { state.stringValue = "Aguardando confirmação do aparelho…" }
    }

    @objc private func toggle() {
        if process != nil { stop(); return }
        userInitiatedHost = true
        refreshLocalIPs()
        refreshPermissionStatus()
        guard let monitor = display.selectedItem?.representedObject as? NSNumber else { state.stringValue = "Tela indisponível."; return }
        let p = Process(), input = Pipe(), output = Pipe()
        var e = env
        let password = fixed ? savedPassword() : nil
        if fixed && password == nil { state.stringValue = "Defina uma senha nas Chaves primeiro."; return }
        if guest { e["STREAM_GUEST"] = fixed ? "fixed" : "temporary" }
        e["STREAM_MAC_DISPLAY"] = monitor.stringValue
        e["STREAM_PER_CLIENT_PERMS"] = "1"
        e["STREAM_DEFAULT_GRANT"] = defaultGrantControl.state == .on ? "desktop" : "view"
        let ceilingIdx = max(0, min(Self.maxBitrateOptions.count - 1, maxBitrate.indexOfSelectedItem))
        let ceilingKbps = Self.maxBitrateOptions[ceilingIdx].kbps
        if ceilingKbps > 0 { e["STREAM_HOST_MAX_KBPS"] = String(ceilingKbps) }
        e["STREAM_PANEL"] = "1"
        e["STREAM_CLIPBOARD"] = "1"
        text.state = .on
        e["STREAM_LOOPBACK"] = sound.state == .on ? "1" : "0"
        e["STREAM_RELIABLE"] = "1"; e["STREAM_UI_VIEW"] = "1"
        if let scope = target.selectedItem?.representedObject as? String, scope == "desktop" {
            fullDesktopControl = true
            application = nil
            e["STREAM_GAME_PID"] = "0"; e["STREAM_INPUT"] = "1"
        } else {
            fullDesktopControl = false
            application = target.selectedItem?.representedObject as? NSRunningApplication
            if let app = application {
                guard !app.isTerminated else { state.stringValue = "Aplicativo encerrado. Reabra este painel."; return }
                if isolate.state == .on { e["STREAM_MAC_APP"] = String(app.processIdentifier) }
                e["STREAM_GAME_PID"] = String(app.processIdentifier); e["STREAM_INPUT"] = "1"
            }
        }
        if let endpoint = returnAudio.selectedItem?.representedObject as? String {
            e["STREAM_MIC_RETURN"] = endpoint
        }
        if libraryAllowed { e["STREAM_LIBRARY"] = "1" }
        e["STREAM_PREVIEW"] = "1"
        camera.state = .on
        p.environment = e; p.arguments = ["available", "0.0.0.0:4343"]
        p.executableURL = executable; p.standardInput = input; p.standardOutput = output
        do { try p.run() } catch { state.stringValue = error.localizedDescription; return }
        pipe = input.fileHandleForWriting; process = p
        permissionWatch = PermissionWatch(control: fullDesktopControl || application != nil)
        checkPermissions()
        let timer = Timer(timeInterval: 0.5, repeats: true) { [weak self, weak p] _ in
            guard let self, let p, self.process === p else { return }
            self.checkPermissions()
        }
        permissionTimer = timer
        RunLoop.main.add(timer, forMode: .common)
        if let password { try? pipe?.write(contentsOf: Data((password + "\n").utf8)) }
        else if guest { rotate() }
        state.stringValue = "Recebendo conexões em qualquer IP deste Mac…"
        refreshHostChrome()
        DispatchQueue.global().async {
            var data = Data()
            while true {
                let chunk = output.fileHandleForReading.availableData
                if chunk.isEmpty { break }
                data.append(chunk)
                while let end = data.firstIndex(of: 10) {
                    let line = String(decoding: data[..<end], as: UTF8.self)
                    data.removeSubrange(...end)
                    DispatchQueue.main.async { if self.process === p { self.event(line) } }
                }
            }
            p.waitUntilExit()
            DispatchQueue.main.async {
                if self.process === p {
                    self.checkPermissions()
                    guard self.process === p else { return }
                    self.stop()
                    self.state.stringValue = "Não foi possível abrir o host (confira as portas 4343 e 4344)."
                }
            }
        }
    }

    private static let pngSig = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
    private static func applyRichClipboard(_ raw: Data) -> String? {
        guard raw.count >= 2, raw.count <= 4 * 1024 * 1024 else { return nil }
        let board = NSPasteboard.general
        if raw[0] == 1 {
            let png = raw.dropFirst()
            guard png.count >= 8, png.starts(with: pngSig) else { return nil }
            board.clearContents()
            board.setData(Data(png), forType: .png)
            return "Imagem recebida na área de transferência."
        }
        if raw[0] == 2, raw.count >= 3 {
            let nlen = (Int(raw[1]) << 8) | Int(raw[2])
            guard nlen > 0, nlen <= 255, raw.count >= 3 + nlen,
                  let name = String(data: raw.subdata(in: 3..<(3 + nlen)), encoding: .utf8),
                  !name.isEmpty, name.utf8.count <= 255, name != ".", name != "..",
                  !name.contains("/"), !name.contains("\\"),
                  !name.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }),
                  let dl = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first else { return nil }
            let fileData = raw.subdata(in: (3 + nlen)..<raw.count)
            guard fileData.count <= 3_900_000 else { return nil }
            let dir = dl.appendingPathComponent("Stream Clipboard", isDirectory: true)
            do { try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true) }
            catch { return nil }
            let fm = FileManager.default
            var candidate = dir.appendingPathComponent(name)
            if fm.fileExists(atPath: candidate.path) {
                let ns = name as NSString
                let stem = ns.deletingPathExtension
                let ext = ns.pathExtension
                var found: URL?
                for i in 1..<1000 {
                    let alt = ext.isEmpty ? "\(stem) (\(i))" : "\(stem) (\(i)).\(ext)"
                    let u = dir.appendingPathComponent(alt)
                    if !fm.fileExists(atPath: u.path) { found = u; break }
                }
                guard let ok = found else { return nil }
                candidate = ok
            }
            do { try fileData.write(to: candidate, options: .atomic) }
            catch { return nil }
            board.clearContents()
            board.writeObjects([candidate as NSURL])
            return "Arquivo recebido: \(candidate.lastPathComponent)"
        }
        return nil
    }
    private func event(_ line: String) {
        if service == nil, ["available", "view", "desktop", "guest"].contains(line) {
            var txt: [String: Data] = [:]
            if let v4 = localIPs.first(where: { StreamAddress($0).map { !$0.isV6 && !$0.isLoopback } ?? false }) {
                txt["ipv4"] = Data(v4.utf8)
            }
            if let v6 = localIPs.first(where: { StreamAddress($0).map { $0.isV6 && !$0.isLoopback } ?? false }) {
                txt["ipv6"] = Data(v6.utf8)
            }
            if !txt.isEmpty {
                let announcement = NetService(domain: "local.", type: "_stream-lan._udp.", name: "", port: 4343)
                announcement.setTXTRecord(NetService.data(fromTXTRecord: txt))
                announcement.publish()
                service = announcement
            }
        }
        if line == "quality" || line.hasPrefix("quality ") {
            showAdjustment(line)
            return
        }
        if line.hasPrefix("session-profile ") {
            let sp = line.split(separator: " ")
            if sp.count >= 5 {
                let dims = sp[1] == "0x0" ? "Nativa" : String(sp[1])
                let fpsStr = String(sp[2])
                let kbpsRaw = String(sp[3]).replacingOccurrences(of: "kbps", with: "")
                let enc = String(sp[4])
                if let kbps = Int(kbpsRaw), (500...150_000).contains(kbps) {
                    sessionTarget = kbps
                    sessionMaxKbps = max(12000, kbps)
                    let mbps = max(1, (kbps + 500) / 1000)
                    state.stringValue = "Sessão ativa · \(dims) · \(fpsStr) · \(mbps) Mbps · \(enc)"
                }
            }
            return
        }
        if line == "guest-active" || line.hasPrefix("viewing ") ||
           line.hasPrefix("streaming-desktop ") || line.hasPrefix("streaming ") {
            activeStream = true
            resetAdjustment(active: true)
        } else if ["guest", "guest-denied", "expired", "available", "desktop", "view", "trusted", "capture-failed"].contains(line)
                    || line.hasPrefix("request ") || line.hasPrefix("pin-request ") {
            activeStream = false
            resetAdjustment()
        }
        if guest {
            switch line {
            case "guest": state.stringValue = fixed ? "Aguardando senha permanente. Somente visualização." : "Senha temporária · " + temporary + "\nVálida por até 2 minutos ou uma sessão."
            case "expired": rotate()
            case "guest-active": temporary = ""; state.stringValue = "Visitante conectado. Somente visualização."
            case "guest-denied": state.stringValue = "Acesso recusado. Aguarde antes de tentar novamente."
            default: break
            }
            return
        }
        if line == "voice-ready" { state.stringValue = "Sessão ativa com voz do aparelho na saída selecionada."; return }
        if line == "audio-unavailable" { state.stringValue = "Saída de voz indisponível. Confira a saída de áudio."; return }
        if line.hasPrefix("pin-request ") {
            let rest = String(line.dropFirst("pin-request ".count))
            let pair = rest.split(separator: " ", maxSplits: 1)
            let reqIP = pair.first.map(String.init) ?? ""
            let reqName = pair.count > 1 ? String(pair[1]) : "Dispositivo"
            clear()
            pinRequestPending = true
            pinTitle.stringValue = "Parear com \(reqName) (\(reqIP))"
            pinAllowControl.state = defaultGrantControl.state
            pinField.stringValue = ""
            state.stringValue = "\(reqName) (\(reqIP)) solicitou pareamento. Digite o PIN de 4 dígitos exibido lá."
            refreshHostChrome()
            onPinRequest?()
            return
        }
        if line.hasPrefix("pin-paired ") || line.hasPrefix("password-paired ") {
            clear()
            state.stringValue = "Dispositivo pareado! Conectando…"
            refresh()
            return
        }
        if line == "pin-wrong" {
            pinRequestPending = false
            pinField.stringValue = ""
            state.stringValue = "PIN incorreto. Tente novamente no cliente."
            refreshHostChrome()
            return
        }
        if line == "pin-denied" {
            clear()
            state.stringValue = "Pareamento recusado."
            return
        }
        if line.hasPrefix("password-denied ") {
            state.stringValue = "Senha permanente incorreta."
            return
        }
        let parts = line.split(separator: " ")
        if parts.count == 3, parts[0] == "extras", let mask = Int(parts[1]) {
            clear()
            guard (0...31).contains(mask), UInt64(parts[2]) != nil else { return }
            nonce = String(parts[2])
            if mask & 1 != 0, text.state == .on, let nonce, let process, let pipe {
                textChannel = TextChannel(nonce, process, pipe)
                send.isHidden = destination == nil
            }
            if mask & 16 != 0, libraryAllowed, let data = try? JSONEncoder().encode(urls.map({ $0.lastPathComponent })) {
                apps.nonce = nonce
                queueAppFrame(data)
                reportApps()
                appTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in self?.reportApps() }
            }
            return
        }
        if parts.count == 3, parts[0] == "extra", nonce != nil, parts[1] != "1" {
            guard let data = Data(base64Encoded: String(parts[2])) else { return }
            if parts[1] == "2", camera.state == .on { showFrame(data) }
            if parts[1] == "16", data.count == 1 { requestApp(Int(data[0])) }
            if parts[1] == "32", destination != nil, let msg = Self.applyRichClipboard(data) {
                state.stringValue = msg
            }
            return
        }
        if parts.count >= 2, parts[0] == "extra", parts[1] == "1" {
            guard parts.count == 3, destination != nil, parts[2].utf8.count <= 21848,
                  let bytes = Data(base64Encoded: String(parts[2])), Self.validText(bytes),
                  let value = String(data: bytes, encoding: .utf8) else { return }
            incoming = value; receive.isHidden = false
            return
        }
        clear()
        if parts.count == 3, parts[0] == "request" {
            guard parts[2].utf8.count == 6, parts[2].utf8.allSatisfy({ (48...57).contains($0) }) else { return }
            code.stringValue = String(parts[2])
            let canControl = fullDesktopControl || application?.isTerminated == false
            caption.isHidden = canControl
            allowControl.isHidden = !canControl
            state.stringValue = "Pedido de \(parts[1]). Confira o código no outro aparelho. " +
                (canControl ? "Por padrão, só visualização. A escolha vale para sessões futuras." : "O vínculo permite apenas visualizar.")
            approve.isHidden = false; deny.isHidden = false
            refreshHostChrome()
            let deadline = DispatchTime.now() + 50
            requestDeadline = deadline
            DispatchQueue.main.asyncAfter(deadline: deadline) { [weak self] in
                guard let self, self.requestDeadline == deadline else { return }
                self.answer(self.deny)
            }
        } else if line == "available" {
            state.stringValue = "Recebendo conexões em qualquer IP deste Mac."
        } else if line == "desktop" || line == "view" || line == "trusted" {
            state.stringValue = "Recebendo conexões. Novos clientes podem entrar com PIN ou senha permanente."
            refresh()
        } else if line.hasPrefix("viewing ") || line.hasPrefix("streaming-desktop ") || line.hasPrefix("streaming ") {
            state.stringValue = "Sessão ativa com \(parts.last ?? ""). Use Pausar para interromper."
        } else if line == "capture-failed" {
            state.stringValue = "Falha na sessão. Abra Permissões para conferir a captura e o controle. Verifique também o FFmpeg."
        }
    }
}
