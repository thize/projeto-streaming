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

// Shared redacted session log store used by both Host and Client on macOS.
enum StreamLogStore {
    static let debugDefaultsKey = "stream.debugLogs"
    static let maxLogBytes: UInt64 = 2 * 1024 * 1024

    static var logDirectoryURL: URL {
        let base = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library")
        return base.appendingPathComponent("Logs/Stream", isDirectory: true)
    }

    static var sessionLogURL: URL {
        logDirectoryURL.appendingPathComponent("macos-session.log")
    }

    static func isDebugEnabled(defaults: UserDefaults = .standard) -> Bool {
        defaults.bool(forKey: debugDefaultsKey)
    }

    static func setDebugEnabled(_ enabled: Bool, defaults: UserDefaults = .standard) {
        defaults.set(enabled, forKey: debugDefaultsKey)
    }

    static func redact(_ line: String) -> String {
        var out = line
        let patterns: [(String, String)] = [
            ("(?i)(password|senha|secret|token|key)\\s*[:=]\\s*\\S+", "$1=[REDACTED]"),
            ("(?i)\\b(pin(?:-view)?\\s+)[0-9]{4,6}\\b", "$1[REDACTED]"),
            ("(?i)\\b(pin\\s+)[0-9]{4,6}\\b", "$1[REDACTED]"),
            ("(?i)\\b(request\\s+\\S+\\s+)[0-9]{6}\\b", "$1[REDACTED]")
        ]
        for (pat, rep) in patterns {
            if let regex = try? NSRegularExpression(pattern: pat) {
                out = regex.stringByReplacingMatches(in: out, range: NSRange(out.startIndex..., in: out), withTemplate: rep)
            }
        }
        return out
    }

    private static let queue = DispatchQueue(label: "local.stream.sessionlog")
    private static let formatter: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    static func append(source: String, line: String) {
        let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let safe = redact(trimmed)
        let entry = "[\(formatter.string(from: Date()))] [\(source)] \(safe)\n"
        queue.async {
            let fm = FileManager.default
            let dir = logDirectoryURL
            try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
            let file = sessionLogURL
            if let attrs = try? fm.attributesOfItem(atPath: file.path),
               let size = attrs[.size] as? UInt64, size > maxLogBytes {
                let prev = dir.appendingPathComponent("macos-session.prev.log")
                try? fm.removeItem(at: prev)
                try? fm.moveItem(at: file, to: prev)
            }
            if !fm.fileExists(atPath: file.path) {
                fm.createFile(atPath: file.path, contents: nil, attributes: [.posixPermissions: 0o600])
            }
            if let handle = try? FileHandle(forWritingTo: file) {
                defer { try? handle.close() }
                _ = try? handle.seekToEnd()
                try? handle.write(contentsOf: Data(entry.utf8))
            }
        }
    }

    @discardableResult
    static func openLogFolder() -> Bool {
        let dir = logDirectoryURL
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return NSWorkspace.shared.open(dir)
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
    static let okSoft = dynamic(0xe8f8f0, 0x173126)
    static let line = dynamic(0xdce1e7, 0x39424e)
    static let text = dynamic(0x202731, 0xedf3fb)
    static let dim = dynamic(0x55616f, 0xb1bfce)
    static let blue = dynamic(0x0965c9, 0x2875d7)
    static let ok = dynamic(0x147047, 0x6ee6ac)
    static let danger = dynamic(0xbb2525, 0xff9999)
    static let dangerSoft = dynamic(0xfdecec, 0x3a1c1e)
    static let dangerBorder = dynamic(0xe8a1a1, 0x7c3538)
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
    static let localNetworkSettingsURL = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork")!
    var permissionProvider: () -> (capture: Bool, input: Bool) = { (CGPreflightScreenCaptureAccess(), AXIsProcessTrusted()) }
    var openSettingsURL: (URL) -> Bool = { NSWorkspace.shared.open($0) }
    var relaunchApp: () -> Void = {
        let bundleURL = Bundle.main.bundleURL
        if bundleURL.pathExtension == "app" {
            let task = Process()
            task.executableURL = URL(fileURLWithPath: "/usr/bin/open")
            task.arguments = ["-n", bundleURL.path]
            try? task.run()
            NSApp.terminate(nil)
        }
    }
    private(set) var permissionStatus = PermissionStatus(capture: true, input: true)
    var hasMissingPermissions: Bool { !permissionStatus.allGranted }
    private(set) var hostAlertMessage: String = ""
    private(set) var hostAlertIsError: Bool = false
    var hasHostAlert: Bool { !hostAlertMessage.isEmpty }
    private var lastHostStderr: String = ""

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

    @objc func recheckPermissions() {
        refreshPermissionStatus()
        if permissionStatus.allGranted {
            state.stringValue = "Todas as permissões autorizadas."
        } else {
            state.stringValue = "Permissões ainda pendentes: " + permissionStatus.missingNames.joined(separator: ", ") + "."
        }
    }

    @objc func relaunchStreamApp() {
        relaunchApp()
    }

    @objc func openHostLogs() {
        _ = StreamLogStore.openLogFolder()
    }

    @objc func dismissHostAlert() {
        hostAlertMessage = ""
        hostAlertIsError = false
        applyMainLayout()
        applyVisibility()
    }

    func showHostAlert(_ message: String, isError: Bool) {
        hostAlertMessage = message
        hostAlertIsError = isError
        hostAlertLabel.stringValue = (isError ? "✕ " : "⚠ ") + message
        hostAlertLabel.textColor = isError ? HostTheme.danger : HostTheme.warning
        hostAlertCard.fill = isError ? HostTheme.dangerSoft : HostTheme.warningSoft
        hostAlertCard.border = isError ? HostTheme.dangerBorder : HostTheme.warningBorder
        applyMainLayout()
        applyVisibility()
        onStatusChanged?()
    }

    func refreshPermissionStatus() {
        let snap = permissionProvider()
        permissionStatus = PermissionStatus(capture: snap.capture, input: snap.input)
        let missingCount = permissionStatus.missingNames.count
        if missingCount == 2 {
            permissionsButton.title = "⚠ Permissões (2)"
            permissionsButton.contentTintColor = HostTheme.danger
        } else if missingCount == 1 {
            permissionsButton.title = "⚠ Permissões (1)"
            permissionsButton.contentTintColor = !permissionStatus.capture ? HostTheme.danger : HostTheme.warning
        } else {
            permissionsButton.title = "✓ Permissões"
            permissionsButton.contentTintColor = HostTheme.ok
        }

        if permissionStatus.capture {
            permScreenStatus.stringValue = "✓ Gravação de Tela: Autorizada"
            permScreenStatus.textColor = HostTheme.ok
        } else {
            permScreenStatus.stringValue = "✕ Gravação de Tela: Pendente (obrigatória para vídeo)"
            permScreenStatus.textColor = HostTheme.danger
        }
        if permissionStatus.input {
            permAccessStatus.stringValue = "✓ Acessibilidade: Autorizada"
            permAccessStatus.textColor = HostTheme.ok
        } else {
            permAccessStatus.stringValue = "✕ Acessibilidade: Pendente (obrigatória para mouse e teclado)"
            permAccessStatus.textColor = HostTheme.warning
        }
        permScreenBtn.title = "Abrir Gravação de Tela"
        permAccessBtn.title = "Abrir Acessibilidade"
        permBannerCard.fill = !permissionStatus.capture ? HostTheme.dangerSoft : HostTheme.warningSoft
        permBannerCard.border = !permissionStatus.capture ? HostTheme.dangerBorder : HostTheme.warningBorder

        applyMainLayout()
        refreshHostChrome()
    }

    @objc private func checkPermissions() {
        let snap = permissionProvider()
        if snap.capture != permissionStatus.capture || snap.input != permissionStatus.input {
            refreshPermissionStatus()
        }
        guard let lost = permissionWatch.check(capture: snap.capture, input: snap.input) else { return }
        stop()
        let msg = "Compartilhamento interrompido. Abra Permissões e reative " + lost + "."
        state.stringValue = msg
        showHostAlert(msg, isError: true)
    }

    static func permissionReport(capture: Bool, input: Bool) -> String {
        let video = capture ? "Gravação de Tela disponível." :
            "Gravação de Tela sem autorização confirmada. Para transmitir uma tela ou um aplicativo, permita a captura para o Stream."
        let control = input ? "Acessibilidade disponível." :
            "Acessibilidade sem autorização confirmada. Para controlar um aplicativo em primeiro plano, permita o acesso para o Stream. Somente visualizar dispensa essa permissão."
        let lan = "Rede Local: em Ajustes do Sistema → Privacidade e Segurança → Rede Local, mantenha o Stream autorizado para descoberta e conexão na rede."
        return [video, control, lan, "Após ativar Gravação de Tela nos Ajustes do Sistema, clique em Reabrir Stream para aplicar."].joined(separator: "\n\n")
    }
    @objc private func showPermissions() {
        guard activeWindow.attachedSheet == nil else { return }
        let snap = permissionProvider()
        let alert = NSAlert()
        alert.messageText = "Permissões deste Mac"
        alert.informativeText = Self.permissionReport(capture: snap.capture, input: snap.input)
        alert.addButton(withTitle: "Reverificar")
        alert.addButton(withTitle: "Gravação de Tela")
        alert.addButton(withTitle: "Acessibilidade")
        alert.addButton(withTitle: "Reabrir Stream")
        alert.addButton(withTitle: "Fechar").keyEquivalent = "\u{1b}"
        alert.beginSheetModal(for: activeWindow) { [weak self] choice in
            guard let self else { return }
            switch choice {
            case .alertFirstButtonReturn: self.recheckPermissions()
            case .alertSecondButtonReturn: self.openSettings(Self.screenCaptureSettingsURL)
            case .alertThirdButtonReturn: self.openSettings(Self.accessibilitySettingsURL)
            case NSApplication.ModalResponse(rawValue: NSApplication.ModalResponse.alertThirdButtonReturn.rawValue + 1):
                self.relaunchStreamApp()
            default: return
            }
        }
    }

    struct CategorizedIP: Equatable {
        let address: String
        let badge: String
    }

    private(set) var localIPs: [String] = []
    private(set) var categorizedIPs: [CategorizedIP] = []
    private var primaryIP: String { localIPs.first ?? "127.0.0.1" }
    private let ipChipsContainer = NSView(frame: .zero)
    private let titleLabel = NSTextField(labelWithString: "Este Mac")
    let permissionsButton = NSButton(title: "Permissões…", target: nil, action: nil)
    private var standaloneChromeViews: [NSView] = []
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
    private let caption = NSTextField(wrappingLabelWithString: "Modo: Desktop inteiro (controle completo)")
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
    private let pinHint = NSTextField(labelWithString: "PIN de 4 dígitos do cliente")
    private let pinField = NSTextField()
    private let pinAllowControl = NSButton(checkboxWithTitle: "Controle", target: nil, action: nil)
    let pinAllowMic = NSButton(checkboxWithTitle: "Mic", target: nil, action: nil)
    let pinAllowCam = NSButton(checkboxWithTitle: "Webcam", target: nil, action: nil)
    let pinAllowClip = NSButton(checkboxWithTitle: "Clipboard", target: nil, action: nil)
    let pinAllowDisp = NSButton(checkboxWithTitle: "Monitor Virtual", target: nil, action: nil)
    let pinAllowApps = NSButton(checkboxWithTitle: "Apps", target: nil, action: nil)
    private var pinGranularCustomized = false
    private var pinPermButtons: [(NSButton, UInt32)] {
        [
            (pinAllowControl, Self.permControl),
            (pinAllowMic, Self.permMicrophone),
            (pinAllowCam, Self.permWebcam),
            (pinAllowClip, Self.permClipboard),
            (pinAllowDisp, Self.permDisplay),
            (pinAllowApps, Self.permApps)
        ]
    }
    private let pinConfirm = NSButton(title: "Conectar", target: nil, action: nil)
    private let pinDeny = NSButton(title: "Recusar", target: nil, action: nil)

    private let hostPwTitle = NSTextField(labelWithString: "Senha permanente do host")
    private let hostPwBadge = NSTextField(labelWithString: "Desativada")
    let hostPwHint = NSTextField(wrappingLabelWithString: "Permite que novos clientes pareiem sozinhos na primeira conexão, sem digitar PIN.")
    private let setHostPwBtn = NSButton(title: "Definir senha…", target: nil, action: nil)
    private let clearHostPwBtn = NSButton(title: "Remover", target: nil, action: nil)

    let hostBadge = NSTextField(labelWithString: "● Pausado")
    private let footerHint = NSTextField(labelWithString: "Todos os IPs · UDP 4343")
    private let settingsNote = NSTextField(wrappingLabelWithString: "As alterações são salvas automaticamente e aplicadas enquanto nenhuma sessão estiver ativa.")
    private var statusCard: HostSurface?
    private var topStatusCardRef: HostSurface?
    private var statusTitleRef: NSTextField?
    private var pairedCardRef: HostSurface?
    private var pairedTitleRef: NSTextField?
    private let permBannerCard = HostSurface(frame: NSMakeRect(20, 478, 470, 106), fill: HostTheme.warningSoft, border: HostTheme.warningBorder, radius: 9)
    private let permScreenStatus = NSTextField(labelWithString: "")
    private let permAccessStatus = NSTextField(labelWithString: "")
    private let permRelaunchNote = NSTextField(wrappingLabelWithString: "Após ativar Gravação de Tela nos Ajustes do Sistema, clique em Reabrir Stream para aplicar.")
    let permScreenBtn = NSButton(title: "Abrir Gravação de Tela", target: nil, action: nil)
    let permAccessBtn = NSButton(title: "Abrir Acessibilidade", target: nil, action: nil)
    let permRecheckBtn = NSButton(title: "Reverificar", target: nil, action: nil)
    let permRelaunchBtn = NSButton(title: "Reabrir Stream", target: nil, action: nil)
    private var permBannerViews: [NSView] = []
    private let hostAlertCard = HostSurface(frame: .zero, fill: HostTheme.dangerSoft, border: HostTheme.dangerBorder, radius: 8)
    private let hostAlertLabel = NSTextField(wrappingLabelWithString: "")
    private let hostAlertLogsBtn = NSButton(title: "Ver Logs", target: nil, action: nil)
    private let hostAlertDismissBtn = NSButton(title: "Fechar", target: nil, action: nil)
    private var hostAlertViews: [NSView] = []
    private var mainViews: [NSView] = []
    private var settingsViews: [NSView] = []
    private var settingsHostView = NSView(frame: NSMakeRect(0, 0, 560, 514))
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
    @objc private func copyCategorizedIP(_ sender: NSButton) {
        guard sender.tag >= 0, sender.tag < categorizedIPs.count else { return }
        let item = categorizedIPs[sender.tag]
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(item.address, forType: .string)
        state.stringValue = "IP \(item.badge) (\(item.address)) copiado."
        sender.title = "Copiado!"
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) { [weak sender] in
            if sender?.title == "Copiado!" { sender?.title = "Copiar" }
        }
    }

    private func rebuildIPChips() {
        for sub in ipChipsContainer.subviews { sub.removeFromSuperview() }
        let bounds = ipChipsContainer.bounds
        guard bounds.width > 0, bounds.height > 0 else { return }
        let shown = Array(categorizedIPs.prefix(hasMissingPermissions ? 2 : 3))
        let rowH: CGFloat = shown.count >= 3 ? 21 : 22
        let gap: CGFloat = 3
        let totalH = CGFloat(shown.count) * rowH + CGFloat(max(0, shown.count - 1)) * gap
        var topY = min(bounds.height, totalH)

        for (idx, item) in shown.enumerated() {
            let y = max(0, topY - rowH)
            topY -= (rowH + gap)

            let pillBg: NSColor
            let pillFg: NSColor
            switch item.badge {
            case "LAN":
                pillBg = HostTheme.okSoft; pillFg = HostTheme.ok
            case "Tailscale":
                pillBg = HostTheme.accentSoft; pillFg = HostTheme.blue
            default:
                pillBg = HostTheme.soft; pillFg = HostTheme.dim
            }

            let pill = HostSurface(frame: NSMakeRect(0, y + 2, 62, rowH - 4), fill: pillBg, border: nil, radius: 4)
            ipChipsContainer.addSubview(pill)
            let badgeLbl = NSTextField(labelWithString: item.badge)
            badgeLbl.frame = NSMakeRect(0, y + 3, 62, rowH - 6)
            badgeLbl.alignment = .center
            badgeLbl.font = .systemFont(ofSize: 10, weight: .semibold)
            badgeLbl.textColor = pillFg
            ipChipsContainer.addSubview(badgeLbl)

            let copyBtn = NSButton(title: "Copiar", target: self, action: #selector(copyCategorizedIP(_:)))
            copyBtn.tag = idx
            copyBtn.controlSize = .small
            copyBtn.bezelStyle = .rounded
            copyBtn.frame = NSMakeRect(bounds.width - 70, y, 70, rowH)
            copyBtn.toolTip = "Copiar \(item.address)"
            ipChipsContainer.addSubview(copyBtn)

            let addrLbl = NSTextField(labelWithString: item.address)
            addrLbl.frame = NSMakeRect(68, y + 2, bounds.width - 144, rowH - 4)
            addrLbl.font = .monospacedSystemFont(ofSize: 11.5, weight: .medium)
            addrLbl.textColor = HostTheme.text
            addrLbl.lineBreakMode = .byTruncatingMiddle
            addrLbl.isSelectable = true
            addrLbl.toolTip = item.address
            ipChipsContainer.addSubview(addrLbl)
        }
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
        var cats: [CategorizedIP] = []
        for ip in v4Lan { cats.append(CategorizedIP(address: ip, badge: "LAN")) }
        for ip in v4Cgnat { cats.append(CategorizedIP(address: ip, badge: "Tailscale")) }
        for ip in v6Ula.sorted() { cats.append(CategorizedIP(address: ip, badge: "IPv6")) }
        if cats.isEmpty {
            cats = [CategorizedIP(address: "127.0.0.1", badge: "LAN")]
        }
        categorizedIPs = cats
        localIPs = cats.map(\.address)
        rebuildIPChips()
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
        let baseY = statusCard?.frame.minY ?? 62
        let cardH = statusCard?.frame.height ?? 116
        let topY = baseY + cardH
        if adjustingSession {
            caption.frame = NSMakeRect(32, topY - 26, 446, 20)
            allowControl.frame = NSMakeRect(32, topY - 28, 446, 22)
            state.frame = NSMakeRect(32, topY - 66, 446, 36)
            adjustment.frame = NSMakeRect(32, baseY + 6, 446, 38)
        } else {
            caption.frame = NSMakeRect(32, topY - 28, 446, 22)
            allowControl.frame = NSMakeRect(32, topY - 30, 446, 24)
            state.frame = NSMakeRect(32, baseY + 34, 446, max(44, topY - 32 - (baseY + 34)))
            adjustment.frame = NSMakeRect(32, baseY + 6, 446, 36)
        }
        code.frame = NSMakeRect(32, baseY + 6, 190, 34)
        preview.frame = NSMakeRect(32, baseY + 6, 84, 46)
        receive.frame = NSMakeRect(230, baseY + 6, 118, 28)
        send.frame = NSMakeRect(354, baseY + 6, 124, 28)
        deny.frame = NSMakeRect(244, baseY + 6, 104, 28)
        approve.frame = NSMakeRect(354, baseY + 6, 124, 28)
    }

    private func applyMainLayout() {
        let showAlert = hasHostAlert
        let alertH: CGFloat = showAlert ? 44 : 0
        let alertGap: CGFloat = showAlert ? 6 : 0

        if hasMissingPermissions {
            // Permissions Action Card at top (y = 478...584, h = 106)
            permBannerCard.frame = NSMakeRect(20, 478, 470, 106)
            permScreenStatus.frame = NSMakeRect(32, 562, permissionStatus.capture ? 446 : 278, 16)
            permScreenBtn.frame = NSMakeRect(314, 559, 164, 22)
            permAccessStatus.frame = NSMakeRect(32, 537, permissionStatus.input ? 446 : 278, 16)
            permAccessBtn.frame = NSMakeRect(314, 534, 164, 22)
            permRelaunchNote.frame = NSMakeRect(32, 506, 446, 26)
            permRecheckBtn.frame = NSMakeRect(32, 482, 98, 22)
            permRelaunchBtn.frame = NSMakeRect(136, 482, 126, 22)

            // IP & Status Card (y = 402...472, h = 70)
            topStatusCardRef?.frame = NSMakeRect(20, 402, 470, 70)
            statusTitleRef?.frame = NSMakeRect(32, 450, 158, 16)
            hostBadge.frame = NSMakeRect(192, 450, 286, 16)
            ipChipsContainer.frame = NSMakeRect(32, 406, 446, 42)

            // Password / PIN Card (y = 298...396, h = 98)
            let base: CGFloat = 298
            pwCardRef?.frame = NSMakeRect(20, base, 470, 98)
            hostPwTitle.frame = NSMakeRect(32, base + 76, 290, 16)
            hostPwBadge.frame = NSMakeRect(334, base + 76, 144, 16)
            hostPwHint.frame = NSMakeRect(32, base + 36, 446, 36)
            setHostPwBtn.frame = NSMakeRect(32, base + 6, 156, 24)
            clearHostPwBtn.frame = NSMakeRect(196, base + 6, 100, 24)

            pinTitle.frame = NSMakeRect(32, base + 78, 446, 16)
            pinField.frame = NSMakeRect(32, base + 46, 86, 26)
            pinHint.frame = NSMakeRect(124, base + 51, 174, 16)
            pinDeny.frame = NSMakeRect(302, base + 45, 82, 28)
            pinConfirm.frame = NSMakeRect(390, base + 45, 88, 28)
            pinAllowControl.frame = NSMakeRect(32, base + 24, 136, 18)
            pinAllowMic.frame = NSMakeRect(176, base + 24, 136, 18)
            pinAllowCam.frame = NSMakeRect(320, base + 24, 146, 18)
            pinAllowClip.frame = NSMakeRect(32, base + 5, 136, 18)
            pinAllowDisp.frame = NSMakeRect(176, base + 5, 136, 18)
            pinAllowApps.frame = NSMakeRect(320, base + 5, 146, 18)

            // Paired Devices Card (y = 188...292, h = 104)
            pairedCardRef?.frame = NSMakeRect(20, 188, 470, 104)
            pairedTitleRef?.frame = NSMakeRect(32, 270, 300, 16)
            devices.frame = NSMakeRect(30, 238, 256, 26)
            rename.frame = NSMakeRect(294, 237, 82, 28)
            revoke.frame = NSMakeRect(382, 237, 94, 28)
            permCtrlBtn.frame = NSMakeRect(32, 214, 136, 18)
            permMicBtn.frame = NSMakeRect(176, 214, 136, 18)
            permCamBtn.frame = NSMakeRect(320, 214, 146, 18)
            permClipBtn.frame = NSMakeRect(32, 193, 136, 18)
            permDispBtn.frame = NSMakeRect(176, 193, 136, 18)
            permAppsBtn.frame = NSMakeRect(320, 193, 146, 18)

            // Compact Status Strip (+ optional Host Alert Banner below)
            let statusBottom: CGFloat = 62 + alertH + alertGap
            let statusH: CGFloat = max(72, 182 - statusBottom)
            statusCard?.frame = NSMakeRect(20, statusBottom, 470, statusH)
            if showAlert {
                hostAlertCard.frame = NSMakeRect(20, 62, 470, alertH)
                hostAlertLabel.frame = NSMakeRect(32, 68, 294, 32)
                hostAlertLogsBtn.frame = NSMakeRect(330, 72, 74, 24)
                hostAlertDismissBtn.frame = NSMakeRect(408, 72, 70, 24)
            }
        } else {
            // IP & Status Card (y = 478...578, h = 100)
            topStatusCardRef?.frame = NSMakeRect(20, 478, 470, 100)
            statusTitleRef?.frame = NSMakeRect(32, 554, 158, 18)
            hostBadge.frame = NSMakeRect(192, 554, 286, 18)
            ipChipsContainer.frame = NSMakeRect(32, 484, 446, 66)

            // Password / PIN Card (y = 362...468, h = 106)
            let base: CGFloat = 362
            pwCardRef?.frame = NSMakeRect(20, base, 470, 106)
            hostPwTitle.frame = NSMakeRect(32, base + 82, 290, 18)
            hostPwBadge.frame = NSMakeRect(334, base + 82, 144, 18)
            hostPwHint.frame = NSMakeRect(32, base + 40, 446, 38)
            setHostPwBtn.frame = NSMakeRect(32, base + 8, 158, 26)
            clearHostPwBtn.frame = NSMakeRect(198, base + 8, 100, 26)

            pinTitle.frame = NSMakeRect(32, base + 82, 446, 18)
            pinField.frame = NSMakeRect(32, base + 49, 86, 28)
            pinHint.frame = NSMakeRect(124, base + 55, 174, 16)
            pinDeny.frame = NSMakeRect(302, base + 49, 82, 28)
            pinConfirm.frame = NSMakeRect(390, base + 49, 88, 28)
            pinAllowControl.frame = NSMakeRect(32, base + 26, 136, 18)
            pinAllowMic.frame = NSMakeRect(176, base + 26, 136, 18)
            pinAllowCam.frame = NSMakeRect(320, base + 26, 146, 18)
            pinAllowClip.frame = NSMakeRect(32, base + 6, 136, 18)
            pinAllowDisp.frame = NSMakeRect(176, base + 6, 136, 18)
            pinAllowApps.frame = NSMakeRect(320, base + 6, 146, 18)

            // Paired Devices Card (y = 236...352, h = 116)
            pairedCardRef?.frame = NSMakeRect(20, 236, 470, 116)
            pairedTitleRef?.frame = NSMakeRect(32, 328, 300, 18)
            devices.frame = NSMakeRect(30, 294, 256, 26)
            rename.frame = NSMakeRect(294, 293, 82, 28)
            revoke.frame = NSMakeRect(382, 293, 94, 28)
            permCtrlBtn.frame = NSMakeRect(32, 266, 136, 20)
            permMicBtn.frame = NSMakeRect(176, 266, 136, 20)
            permCamBtn.frame = NSMakeRect(320, 266, 146, 20)
            permClipBtn.frame = NSMakeRect(32, 243, 136, 20)
            permDispBtn.frame = NSMakeRect(176, 243, 136, 20)
            permAppsBtn.frame = NSMakeRect(320, 243, 146, 20)

            // Compact Activity Strip (116px max instead of 186px dead space!)
            let statusH: CGFloat = 114
            let statusY: CGFloat = 226 - statusH
            statusCard?.frame = NSMakeRect(20, statusY, 470, statusH)
            if showAlert {
                hostAlertCard.frame = NSMakeRect(20, 62, 470, alertH)
                hostAlertLabel.frame = NSMakeRect(32, 68, 294, 32)
                hostAlertLogsBtn.frame = NSMakeRect(330, 72, 74, 24)
                hostAlertDismissBtn.frame = NSMakeRect(408, 72, 70, 24)
            }
        }
        rebuildIPChips()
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
        if StreamLogStore.isDebugEnabled(defaults: defaults) {
            e["STREAM_DEBUG_LOG"] = "1"
        }
        return e
    }

    private func updateCaption() {
        if let scope = target.selectedItem?.representedObject as? String, scope == "desktop" {
            caption.stringValue = "Modo: Desktop inteiro (controle completo)"
        } else if let app = target.selectedItem?.representedObject as? NSRunningApplication {
            let appName = app.localizedName ?? "aplicativo"
            if isolate.state == .on {
                caption.stringValue = "Modo: App isolado (\(appName))"
            } else {
                caption.stringValue = "Modo: Controlar \(appName) (tela inteira)"
            }
        } else {
            caption.stringValue = "Modo: Somente visualizar"
        }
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
        let showAlert = !settingsVisible && hasHostAlert
        for v in hostAlertViews { v.isHidden = !showAlert }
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
        } else if !permissionStatus.capture {
            hostBadge.stringValue = "● Gravação de Tela pendente"
            hostBadge.textColor = HostTheme.danger
        } else if !permissionStatus.input {
            hostBadge.stringValue = "● Somente visualização (sem Acessibilidade)"
            hostBadge.textColor = HostTheme.warning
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
        let sCard = HostSurface(frame: NSMakeRect(20, 112, 470, 114), fill: HostTheme.soft, border: HostTheme.line, radius: 9)
        statusCard = sCard
        standaloneChromeViews = [canvas, topBarBg, topLine, footerBg, footerLine]
        for bg in [canvas, topBarBg, topLine, footerBg, footerLine, sCard] { root.addSubview(bg) }

        func label(_ text: String, size: CGFloat = 12, weight: NSFont.Weight = .regular, color: NSColor = HostTheme.dim) -> NSTextField {
            let field = NSTextField(labelWithString: text)
            field.font = .systemFont(ofSize: size, weight: weight)
            field.textColor = color
            field.lineBreakMode = .byTruncatingTail
            return field
        }

        // Header na linha y == 596 (limpo, sem "Criar sala…").
        titleLabel.font = .systemFont(ofSize: 20, weight: .semibold)
        titleLabel.textColor = HostTheme.text
        permissionsButton.target = self
        permissionsButton.action = #selector(showPermissions)
        permissionsButton.toolTip = "Verificar Gravação de Tela, Acessibilidade e Rede Local"

        hostBadge.alignment = .right
        hostBadge.font = .systemFont(ofSize: 11.5, weight: .semibold)
        hostBadge.textColor = HostTheme.dim
        hostBadge.lineBreakMode = .byTruncatingTail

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
        caption.font = .systemFont(ofSize: 11.5, weight: .medium)
        caption.maximumNumberOfLines = 0
        caption.lineBreakMode = .byWordWrapping
        state.textColor = HostTheme.text
        state.font = .systemFont(ofSize: 12.5, weight: .medium)
        state.maximumNumberOfLines = 0
        state.lineBreakMode = .byWordWrapping
        adjustment.font = .systemFont(ofSize: 11.5, weight: .medium)
        adjustment.textColor = HostTheme.blue
        adjustment.maximumNumberOfLines = 0
        adjustment.lineBreakMode = .byWordWrapping
        adjustment.setAccessibilityLabel("Ajuste automático de vídeo")
        adjustment.isHidden = true

        // Permissions Action Card
        permScreenStatus.font = .systemFont(ofSize: 11.5, weight: .semibold)
        permScreenStatus.lineBreakMode = .byTruncatingTail
        permAccessStatus.font = .systemFont(ofSize: 11.5, weight: .semibold)
        permAccessStatus.lineBreakMode = .byTruncatingTail
        permRelaunchNote.font = .systemFont(ofSize: 10.5)
        permRelaunchNote.textColor = HostTheme.dim
        permRelaunchNote.maximumNumberOfLines = 0
        permRelaunchNote.lineBreakMode = .byWordWrapping
        permScreenBtn.controlSize = .small
        permScreenBtn.target = self; permScreenBtn.action = #selector(openScreenCaptureSettings)
        permAccessBtn.controlSize = .small
        permAccessBtn.target = self; permAccessBtn.action = #selector(openAccessibilitySettings)
        permRecheckBtn.controlSize = .small
        permRecheckBtn.target = self; permRecheckBtn.action = #selector(recheckPermissions)
        permRelaunchBtn.controlSize = .small
        permRelaunchBtn.target = self; permRelaunchBtn.action = #selector(relaunchStreamApp)

        // Persistent Host Alert Banner
        hostAlertLabel.font = .systemFont(ofSize: 11, weight: .semibold)
        hostAlertLabel.maximumNumberOfLines = 2
        hostAlertLabel.lineBreakMode = .byWordWrapping
        hostAlertLogsBtn.controlSize = .small
        hostAlertLogsBtn.target = self; hostAlertLogsBtn.action = #selector(openHostLogs)
        hostAlertDismissBtn.controlSize = .small
        hostAlertDismissBtn.target = self; hostAlertDismissBtn.action = #selector(dismissHostAlert)

        let topStatusCard = HostSurface(frame: NSMakeRect(20, 478, 470, 100), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        topStatusCardRef = topStatusCard
        let statusTitle = label("Endereços deste Mac", size: 13, weight: .semibold, color: HostTheme.text)
        statusTitleRef = statusTitle

        let middleCard = HostSurface(frame: NSMakeRect(20, 362, 470, 106), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        pwCardRef = middleCard
        hostPwTitle.font = .systemFont(ofSize: 13, weight: .semibold); hostPwTitle.textColor = HostTheme.text
        hostPwBadge.alignment = .right; hostPwBadge.font = .systemFont(ofSize: 11.5, weight: .semibold)
        hostPwHint.font = .systemFont(ofSize: 11.5); hostPwHint.textColor = HostTheme.dim
        hostPwHint.maximumNumberOfLines = 0
        hostPwHint.lineBreakMode = .byWordWrapping
        hostPwHint.usesSingleLineMode = false
        setHostPwBtn.target = self; setHostPwBtn.action = #selector(setPassword)
        clearHostPwBtn.target = self; clearHostPwBtn.action = #selector(clearHostPassword)
        clearHostPwBtn.contentTintColor = HostTheme.danger

        pinTitle.font = .systemFont(ofSize: 12.5, weight: .semibold); pinTitle.textColor = HostTheme.blue
        pinHint.font = .systemFont(ofSize: 11); pinHint.textColor = HostTheme.dim
        pinField.font = .monospacedDigitSystemFont(ofSize: 17, weight: .semibold)
        pinField.placeholderString = "0000"
        pinField.alignment = .center
        pinField.target = self; pinField.action = #selector(confirmPin)
        for (btn, _) in pinPermButtons {
            btn.controlSize = .small
            btn.font = .systemFont(ofSize: 11)
            btn.state = .on
            btn.target = self
            btn.action = #selector(pinPermissionToggled)
        }
        pinConfirm.target = self; pinConfirm.action = #selector(confirmPin)
        pinConfirm.bezelColor = HostTheme.blue
        pinDeny.target = self; pinDeny.action = #selector(denyPin)
        pinDeny.contentTintColor = HostTheme.danger

        let pairedCard = HostSurface(frame: NSMakeRect(20, 236, 470, 116), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        pairedCardRef = pairedCard
        let pairedTitle = label("Dispositivos pareados", size: 13, weight: .semibold, color: HostTheme.text)
        pairedTitleRef = pairedTitle

        // Settings view (Configurações do Host — 3 cards claros em container próprio para a tela unificada de Config.)
        settingsHostView = NSView(frame: NSMakeRect(0, 0, 560, 516))
        let cardDisplay = HostSurface(frame: NSMakeRect(0, 366, 560, 144), fill: HostTheme.card, border: HostTheme.line, radius: 10)
        let cardDisplayTitle = label("Tela e Monitor", size: 13.5, weight: .semibold, color: HostTheme.text)
        let displayLbl = label("Monitor físico padrão:", size: 12, color: HostTheme.dim)
        let maxBitrateLbl = label("Limite de bitrate:", size: 12, color: HostTheme.dim)

        let cardAudio = HostSurface(frame: NSMakeRect(0, 214, 560, 140), fill: HostTheme.card, border: HostTheme.line, radius: 10)
        let cardAudioTitle = label("Hardware de Áudio e Webcam", size: 13.5, weight: .semibold, color: HostTheme.text)
        let voiceLbl = label("Saída da voz do cliente:", size: 12, color: HostTheme.dim)
        let perClientHint = NSTextField(wrappingLabelWithString: "Controle, Mic, Webcam, Clipboard, Monitor Virtual e Apps são configurados por cliente em Host → Dispositivos pareados (estilo Artemis).")
        perClientHint.font = .systemFont(ofSize: 11.5)
        perClientHint.textColor = HostTheme.dim
        perClientHint.maximumNumberOfLines = 0
        perClientHint.lineBreakMode = .byWordWrapping

        let cardAccess = HostSurface(frame: NSMakeRect(0, 44, 560, 158), fill: HostTheme.card, border: HostTheme.line, radius: 10)
        let cardAccessTitle = label("Acesso e Aplicativo", size: 13.5, weight: .semibold, color: HostTheme.text)
        let grantLbl = label("Permissão padrão:", size: 12, color: HostTheme.dim)
        let scopeLbl = label("Escopo:", size: 12, color: HostTheme.dim)

        settingsNote.font = .systemFont(ofSize: 11.5)
        settingsNote.textColor = HostTheme.dim
        settingsNote.maximumNumberOfLines = 0
        settingsNote.lineBreakMode = .byWordWrapping

        footerHint.font = .systemFont(ofSize: 12)
        footerHint.textColor = HostTheme.dim

        let fixedRows: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (titleLabel, 20, 596, 280, 30), (permissionsButton, 314, 596, 176, 32),
            (adjustment, 32, 118, 446, 38), (caption, 32, 198, 446, 22), (allowControl, 32, 196, 446, 24),
            (state, 32, 146, 446, 48), (preview, 32, 118, 84, 46),
            (code, 32, 118, 190, 34), (receive, 230, 118, 118, 28), (send, 354, 118, 124, 28),
            (deny, 244, 118, 104, 28), (approve, 354, 118, 124, 28),
            (footerHint, 20, 18, 276, 20), (start, 304, 12, 186, 32),
            (access, 0, 0, 10, 10), (configure, 0, 0, 10, 10),
            (camera, 0, 0, 10, 10), (defaultGrantControl, 0, 0, 10, 10)
        ]
        let mainLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (topStatusCard, 20, 478, 470, 100), (statusTitle, 32, 554, 158, 18), (hostBadge, 192, 554, 286, 18),
            (ipChipsContainer, 32, 484, 446, 66),
            (pairedCard, 20, 236, 470, 116), (pairedTitle, 32, 328, 300, 18),
            (devices, 30, 294, 256, 26), (rename, 294, 293, 82, 28), (revoke, 382, 293, 94, 28),
            (permCtrlBtn, 32, 266, 136, 20), (permMicBtn, 176, 266, 136, 20), (permCamBtn, 320, 266, 146, 20),
            (permClipBtn, 32, 243, 136, 20), (permDispBtn, 176, 243, 136, 20), (permAppsBtn, 320, 243, 146, 20)
        ]
        let permLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (permBannerCard, 20, 478, 470, 106),
            (permScreenStatus, 32, 562, 278, 16),
            (permScreenBtn, 314, 559, 164, 22),
            (permAccessStatus, 32, 537, 278, 16),
            (permAccessBtn, 314, 534, 164, 22),
            (permRelaunchNote, 32, 506, 446, 26),
            (permRecheckBtn, 32, 482, 98, 22),
            (permRelaunchBtn, 136, 482, 126, 22)
        ]
        let alertLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (hostAlertCard, 20, 62, 470, 44),
            (hostAlertLabel, 32, 68, 294, 32),
            (hostAlertLogsBtn, 330, 72, 74, 24),
            (hostAlertDismissBtn, 408, 72, 70, 24)
        ]
        let pwLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (hostPwTitle, 32, 444, 290, 18), (hostPwBadge, 334, 444, 144, 18),
            (hostPwHint, 32, 402, 446, 38),
            (setHostPwBtn, 32, 370, 158, 26), (clearHostPwBtn, 198, 370, 100, 26)
        ]
        let pinLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (pinTitle, 32, 444, 446, 18),
            (pinField, 32, 411, 86, 28),
            (pinHint, 124, 417, 174, 16),
            (pinDeny, 302, 411, 82, 28),
            (pinConfirm, 390, 411, 88, 28),
            (pinAllowControl, 32, 388, 136, 18),
            (pinAllowMic, 176, 388, 136, 18),
            (pinAllowCam, 320, 388, 146, 18),
            (pinAllowClip, 32, 368, 136, 18),
            (pinAllowDisp, 176, 368, 136, 18),
            (pinAllowApps, 320, 368, 146, 18)
        ]
        let settingsLayout: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (cardDisplay, 0, 366, 560, 144),
            (cardDisplayTitle, 18, 480, 240, 20), (virtualDisplayBadge, 280, 481, 262, 18),
            (displayLbl, 18, 440, 150, 18), (display, 172, 434, 370, 26),
            (maxBitrateLbl, 18, 398, 150, 18), (maxBitrate, 172, 392, 370, 26),

            (cardAudio, 0, 214, 560, 140),
            (cardAudioTitle, 18, 326, 300, 20),
            (sound, 18, 298, 260, 22),
            (voiceLbl, 18, 266, 150, 18), (returnAudio, 172, 260, 370, 26),
            (perClientHint, 18, 220, 524, 36),

            (cardAccess, 0, 44, 560, 158),
            (cardAccessTitle, 18, 174, 250, 20), (autoListen, 268, 173, 274, 22),
            (grantLbl, 18, 134, 120, 18), (defaultGrantPopup, 142, 128, 170, 26),
            (library, 326, 126, 216, 28),
            (scopeLbl, 18, 94, 62, 18), (target, 82, 88, 460, 26),
            (isolate, 82, 58, 460, 22),

            (settingsNote, 4, 4, 552, 34)
        ]

        for (view, x, y, w, h) in fixedRows {
            view.frame = NSMakeRect(x, y, w, h)
            root.addSubview(view)
        }
        middleCard.frame = NSMakeRect(20, 362, 470, 106)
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
        for (view, x, y, w, h) in alertLayout {
            view.frame = NSMakeRect(x, y, w, h)
            root.addSubview(view)
            hostAlertViews.append(view)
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

    private(set) var idleRestartCount = 0

    private func restartIfIdle() {
        guard userInitiatedHost, process != nil, !activeStream, !pinRequestPending, code.stringValue.isEmpty, !restartingIdle else { return }
        idleRestartCount += 1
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
        updateCaption()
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

        let wrapperX = floor((width - 510) / 2)
        let wrapper = NSView(frame: NSMakeRect(wrapperX, floor(topOffset / 2), 510, 646))
        let excludedChrome = Set(standaloneChromeViews.map(ObjectIdentifier.init))
        let barItems = Set([titleLabel, permissionsButton, footerHint, start].map(ObjectIdentifier.init))
        for view in source.subviews {
            let oid = ObjectIdentifier(view)
            view.removeFromSuperview()
            if excludedChrome.contains(oid) {
                continue
            }
            if barItems.contains(oid) {
                container.addSubview(view)
            } else {
                wrapper.addSubview(view)
            }
        }
        // Align header and footer controls flush inside the full-width top and bottom bars.
        titleLabel.frame = NSMakeRect(wrapperX + 20, height - 46, 280, 30)
        permissionsButton.frame = NSMakeRect(wrapperX + 314, height - 46, 176, 32)
        footerHint.frame = NSMakeRect(wrapperX + 20, 18, 276, 20)
        start.frame = NSMakeRect(wrapperX + 304, 12, 186, 32)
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
            updateCaption()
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
    @objc func selectedDeviceChanged() {
        syncPeerPermissionButtons()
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

    @objc private func pinPermissionToggled() {
        pinGranularCustomized = true
    }

    @objc private func confirmPin() {
        guard pinRequestPending, let pipe else { return }
        let digits = pinField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard digits.utf8.count == 4, digits.utf8.allSatisfy({ (48...57).contains($0) }) else {
            state.stringValue = "Digite os 4 dígitos exibidos na tela do cliente."
            return
        }
        var mask: UInt32 = 0
        for (btn, bit) in pinPermButtons where btn.state == .on {
            mask |= bit
        }
        let cmdLine: String
        if !pinGranularCustomized && pinAllowControl.state == .off {
            cmdLine = "pin-view \(digits)"
        } else if mask == Self.permAll {
            cmdLine = "pin \(digits)"
        } else if mask == 0 {
            cmdLine = "pin-view \(digits)"
        } else {
            cmdLine = String(format: "pin %@ 0x%x", digits, mask)
        }
        let line = Data("\(cmdLine)\n".utf8)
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
        let p = Process(), input = Pipe(), output = Pipe(), errPipe = Pipe()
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
        lastHostStderr = ""
        p.environment = e; p.arguments = ["available", "0.0.0.0:4343"]
        p.executableURL = executable; p.standardInput = input; p.standardOutput = output; p.standardError = errPipe
        do { try p.run() } catch {
            StreamLogStore.append(source: "host", line: "failed to spawn stream available: \(error.localizedDescription)")
            state.stringValue = error.localizedDescription
            showHostAlert("Falha ao iniciar o Host: \(error.localizedDescription)", isError: true)
            return
        }
        StreamLogStore.append(source: "host", line: "started stream available on 0.0.0.0:4343")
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
            var errData = Data()
            while true {
                let chunk = errPipe.fileHandleForReading.availableData
                if chunk.isEmpty { break }
                errData.append(chunk)
                while let end = errData.firstIndex(of: 10) {
                    let line = String(decoding: errData[..<end], as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                    errData.removeSubrange(...end)
                    if !line.isEmpty {
                        StreamLogStore.append(source: "host-stderr", line: line)
                        let clipped = String(line.prefix(180))
                        DispatchQueue.main.async {
                            if self.process === p {
                                self.lastHostStderr = clipped
                                let low = clipped.lowercased()
                                if low.contains("screen recording") || low.contains("gravação de tela") || low.contains("cgwindowlist") || low.contains("capture failed") {
                                    self.showHostAlert("Falha na captura: \(clipped)", isError: true)
                                }
                            }
                        }
                    }
                }
            }
            let tail = String(decoding: errData, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            if !tail.isEmpty {
                StreamLogStore.append(source: "host-stderr", line: tail)
                DispatchQueue.main.async { if self.process === p { self.lastHostStderr = String(tail.prefix(180)) } }
            }
        }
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
                    let stderrNote = self.lastHostStderr
                    self.checkPermissions()
                    guard self.process === p else { return }
                    self.stop()
                    let msg = stderrNote.isEmpty
                        ? "Não foi possível abrir o host (confira as portas 4343 e 4344)."
                        : "Host encerrado: \(stderrNote)"
                    self.state.stringValue = msg
                    self.showHostAlert(msg, isError: true)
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
    func event(_ line: String) {
        if !line.hasPrefix("extra 2 ") && (StreamLogStore.isDebugEnabled(defaults: defaults) || line.hasPrefix("host-error ") || line.hasPrefix("host-warning ") || line.hasPrefix("permission-missing ") || line.hasPrefix("capture-failed")) {
            StreamLogStore.append(source: "host", line: line)
        }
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
        if line.hasPrefix("permission-missing ") {
            let rest = String(line.dropFirst("permission-missing ".count))
            let pair = rest.split(separator: " ", maxSplits: 1)
            let kind = pair.first.map(String.init) ?? "both"
            let human = pair.count > 1 ? String(pair[1]) : ""
            let fallback: String
            switch kind {
            case "screen_recording":
                fallback = "Gravação de Tela pendente. Autorize o Stream em Ajustes do Sistema e reabra o app."
            case "accessibility":
                fallback = "Acessibilidade pendente. Clientes conectam somente em visualização até autorizar."
            default:
                fallback = "Gravação de Tela e Acessibilidade pendentes. Autorize o Stream nos Ajustes do Sistema."
            }
            let message = human.isEmpty ? fallback : human
            showHostAlert(message, isError: kind != "accessibility")
            refreshPermissionStatus()
            return
        }
        if line.hasPrefix("host-error ") {
            let rest = String(line.dropFirst("host-error ".count))
            let pair = rest.split(separator: " ", maxSplits: 1)
            let code = pair.first.map(String.init) ?? "error"
            let human = pair.count > 1 ? String(pair[1]) : "Erro no host (\(code))."
            state.stringValue = human
            showHostAlert(human, isError: true)
            return
        }
        if line.hasPrefix("host-warning ") {
            let rest = String(line.dropFirst("host-warning ".count))
            let pair = rest.split(separator: " ", maxSplits: 1)
            let code = pair.first.map(String.init) ?? "warning"
            let human = pair.count > 1 ? String(pair[1]) : "Aviso no host (\(code))."
            showHostAlert(human, isError: false)
            return
        }
        if line == "quality" || line.hasPrefix("quality ") {
            showAdjustment(line)
            return
        }
        if line.hasPrefix("session-profile ") {
            if hasHostAlert { dismissHostAlert() }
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
            if hasHostAlert { dismissHostAlert() }
            resetAdjustment(active: true)
        } else if ["guest", "guest-denied", "expired", "available", "desktop", "view", "trusted", "capture-failed"].contains(line)
                    || line.hasPrefix("capture-failed ")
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
            pinGranularCustomized = false
            pinTitle.stringValue = "Parear com \(reqName) (\(reqIP))"
            let defState = defaultGrantControl.state
            for (btn, _) in pinPermButtons { btn.state = defState }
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
        } else if line == "capture-failed" || line.hasPrefix("capture-failed ") {
            let reason = line.hasPrefix("capture-failed ") ? String(line.dropFirst("capture-failed ".count)).trimmingCharacters(in: .whitespacesAndNewlines) : ""
            let msg = reason.isEmpty
                ? "Falha na captura. Abra Permissões para conferir Gravação de Tela e Acessibilidade."
                : "Falha na captura: \(reason)"
            state.stringValue = msg
            showHostAlert(msg, isError: true)
        }
    }
}
