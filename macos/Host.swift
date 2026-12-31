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

final class HostPanel: NSObject, NSWindowDelegate {
    let window = NSWindow(contentRect: NSMakeRect(0, 0, 510, 646),
                          styleMask: [.titled, .closable], backing: .buffered, defer: false)
    private let defaults = UserDefaults.standard
    private let returnAudio: NSPopUpButton = Popup()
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
    private var hostAlertCode = "host"
    var hasHostAlert: Bool { !hostAlertMessage.isEmpty }
    private var lastHostStderr: String = ""

    @objc func dismissHostAlert() {
        hostAlertMessage = ""
        hostAlertIsError = false
        openDetails.remove("alert")
        layoutPage()
        onStatusChanged?()
    }

    func showHostAlert(_ message: String, isError: Bool, code: String = "host") {
        hostAlertMessage = message
        hostAlertIsError = isError
        hostAlertCode = code
        if isError { NSApp?.requestUserAttention(.informationalRequest) }
        layoutPage()
        onStatusChanged?()
    }

    func refreshPermissionStatus() {
        let snap = permissionProvider()
        let wasMissing = hasMissingPermissions
        permissionStatus = PermissionStatus(capture: snap.capture, input: snap.input)
        if wasMissing != hasMissingPermissions { permOpenChoice = nil }
        refreshHostChrome()
    }

    private var permissionTimer: Timer?
    private var permissionWatch = PermissionWatch(control: false)
    private var activeObserver: NSObjectProtocol?

    deinit {
        if let activeObserver { NotificationCenter.default.removeObserver(activeObserver) }
    }

    var requestPermissionGuide: (() -> Void)?
    var guideSettings: ((URL) -> Void)?
    private func openSettings(_ url: URL) {
        if openSettingsURL(url) {
            guideSettings?(url)
        } else {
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


    @objc private func checkPermissions() {
        let snap = permissionProvider()
        if snap.capture != permissionStatus.capture || snap.input != permissionStatus.input {
            refreshPermissionStatus()
        }
        guard let lost = permissionWatch.check(capture: snap.capture, input: snap.input) else { return }
        stop()
        let msg = "Compartilhamento interrompido. Abra Permissões e reative " + lost + "."
        state.stringValue = msg
        showHostAlert(msg, isError: true, code: "permission-lost")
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
    let permissionsButton = StatusPill("", .normal)
    var onPillClick: (() -> Void)?
    private let target = Popup()
    private let text = NSButton(checkboxWithTitle: "Clipboard (texto, imagens, arquivos)", target: nil, action: nil)
    private let send = Btn("Enviar texto", .normal, .small)
    private let receive = Btn("Ver texto", .normal, .small)
    private var nonce: String?
    private var incoming: String?
    var board = NSPasteboard.general
    private let sound = Switch("Enviar áudio do sistema")
    private let autoListen = Switch("Receber conexões ao abrir o app")
    private let defaultGrantControl = NSButton(checkboxWithTitle: "Controle completo por padrão ao parear", target: nil, action: nil)
    private let state = NSTextField(wrappingLabelWithString: "")
    private let code = NSTextField(labelWithString: "")
    private let start = Btn.icon("pause", "Pausar Host")
    var pauseButton: NSButton { start }
    private let revoke = Btn("Revogar acesso…", .danger, .small, symbol: "trash")
    private let caption = NSTextField(wrappingLabelWithString: "Modo: Desktop inteiro (controle completo)")
    private let allowControl = NSButton(checkboxWithTitle: "Registrar este aparelho com controle", target: nil, action: nil)
    private var requestDeadline: DispatchTime?
    private let approve = Btn("Registrar", .primary, .small)
    private let deny = Btn("Recusar", .normal, .small)
    private var service: NetService?
    private var process: Process?
    private var pipe: FileHandle?
    private var application: NSRunningApplication?
    private var fullDesktopControl = false
    private let writeQueue = DispatchQueue(label: "stream.host.commands")
    private let library = Btn("Escolher apps…", .normal, .regular)
    private let camera = NSButton(checkboxWithTitle: "Prévia da câmera", target: nil, action: nil)
    private let webcamPopup = NSPopUpButton()
    private let allowVirtualDisplay = NSButton(checkboxWithTitle: "Permitir que clientes criem Monitor Virtual (CGVirtualDisplay)", target: nil, action: nil)
    private let defaultGrantPopup = Popup()
    private let virtualDisplayBadge = NSTextField(labelWithString: "● Nativo do macOS disponível")
    private let preview = NSImageView()
    private var expiration: Timer?
    private var urls: [URL] = []
    private let rename = Btn("Renomear", .normal, .small, symbol: "pencil")
    private let devices = NSPopUpButton()
    static let permControl: UInt32 = 1 << 0
    static let permClipboard: UInt32 = 1 << 1
    static let permMicrophone: UInt32 = 1 << 2
    static let permWebcam: UInt32 = 1 << 3
    static let permDisplay: UInt32 = 1 << 4
    static let permApps: UInt32 = 1 << 5
    static let permAll: UInt32 = 0x3f
    let permCtrlBtn = Btn("Controle", .pill, .small, symbol: "computermouse")
    let permMicBtn = Btn("Mic", .pill, .small, symbol: "mic")
    let permCamBtn = Btn("Webcam", .pill, .small, symbol: "video")
    let permClipBtn = Btn("Clipboard", .pill, .small, symbol: "doc.on.clipboard")
    let permDispBtn = Btn("Monitor Virtual", .pill, .small, symbol: "display")
    let permAppsBtn = Btn("Apps", .pill, .small, symbol: "square.grid.2x2")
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
    private let pinField = InputField(frame: .zero)
    private let pinAllowControl = Switch("Controle")
    let pinAllowMic = Switch("Mic")
    let pinAllowCam = Switch("Webcam")
    let pinAllowClip = Switch("Clipboard")
    let pinAllowDisp = Switch("Monitor Virtual")
    let pinAllowApps = Switch("Apps")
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
    private let pinConfirm = Btn("Autorizar e Conectar", .primary, .regular)
    private let pinDeny = Btn("Recusar", .normal, .regular)

    let hostPwHint = NSTextField(wrappingLabelWithString: "Permite que novos clientes pareiem sozinhos na primeira conexão, sem digitar PIN.")
    private let setHostPwBtn = Btn("Definir senha…", .normal, .small, symbol: "lock")
    private let clearHostPwBtn = Btn("Remover", .danger, .small)

    let hostBadge = NSTextField(labelWithString: "● Pausado")
    let permScreenBtn = Btn("Abrir Ajustes", .primary, .small)
    let permAccessBtn = Btn("Abrir Ajustes", .normal, .small)
    let permRecheckBtn = Btn("Reverificar", .ghost, .small)
    let permRelaunchBtn = Btn("Reabrir Stream", .normal, .small)

    // Página "Este Mac" e ajustes do Host, em coordenadas invertidas.
    let page = FlippedView(frame: NSMakeRect(0, 0, 908, 688))
    private let pageBackdrop = FlippedView(frame: .zero)
    private let settingsHostView = FlippedView(frame: NSMakeRect(0, 0, 640, 400))
    private var pageReady = false
    private var permOpenChoice: Bool?
    var permOpen: Bool { permOpenChoice ?? hasMissingPermissions }
    private var openDetails = Set<String>()
    private var expandedDevice: String?
    private var copiedKey: String?

    private var persistentControls: [NSView] {
        [permScreenBtn, permAccessBtn, permRecheckBtn, permRelaunchBtn, hostBadge, state, caption, allowControl,
         adjustment, preview, code, receive, send, deny, approve, pinTitle, pinHint, pinField, pinConfirm, pinDeny,
         pinAllowControl, pinAllowMic, pinAllowCam, pinAllowClip, pinAllowDisp, pinAllowApps,
         hostPwHint, setHostPwBtn, clearHostPwBtn, rename, revoke,
         permCtrlBtn, permMicBtn, permCamBtn, permClipBtn, permDispBtn, permAppsBtn]
    }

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

    // MARK: - Permissões

    var missingCount: Int { permissionStatus.missingNames.count }
    var permissionTone: Tone { permissionStatus.allGranted ? .ok : (permissionStatus.capture ? .warn : .err) }
    var permissionTitle: String {
        permissionStatus.allGranted ? "Permissões deste Mac" : "Falta liberar " + permissionStatus.missingNames.joined(separator: " e ")
    }
    var permissionCode: String { permissionStatus.allGranted ? "2/2" : (permissionStatus.capture ? "ACC0" : "CAP0") }
    var permissionConsequence: String {
        permissionStatus.capture ? "Clientes veem a tela, mas mouse e teclado não funcionam." : "Permita a gravação para transmitir a tela deste Mac."
    }
    var permissionStep: String {
        "Em Ajustes → Privacidade e Segurança → " + permissionStatus.missingNames.joined(separator: " e ") + ", ative o Stream. O painel é atualizado automaticamente."
    }
    var permissionTrace: String {
        "CGPreflightScreenCaptureAccess() = \(permissionStatus.capture)\nAXIsProcessTrusted() = \(permissionStatus.input)\nmacOS \(ProcessInfo.processInfo.operatingSystemVersionString)"
    }
    var permissionReportText: String {
        "Stream · \(permissionTitle) [\(permissionCode)]\n\(permissionConsequence)\n\(permissionTrace)"
    }

    func togglePermissions() {
        permOpenChoice = !permOpen
        layoutPage()
    }
    func showPermissionsCard() {
        permOpenChoice = true
        layoutPage()
    }

    @objc private func pillClicked() {
        if let onPillClick { onPillClick() } else { showPermissions() }
    }

    private func flashCopied(_ key: String) {
        copiedKey = key
        layoutPage()
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) { [weak self] in
            guard let self, self.copiedKey == key else { return }
            self.copiedKey = nil
            self.layoutPage()
        }
    }

    private func reportButtons(_ key: String, _ text: @escaping () -> String) -> [NSButton] {
        let copy = Btn(copiedKey == key ? "Copiado" : "Copiar relatório", .ghost, .small,
                       symbol: copiedKey == key ? "checkmark" : "doc.on.doc", onClick: { [weak self] in
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(StreamLogStore.redact(text()), forType: .string)
            self?.flashCopied(key)
        })
        copy.reserve = ["Copiar relatório"]
        let logs = Btn("Abrir logs", .ghost, .small, symbol: "terminal", target: self, action: #selector(openHostLogs))
        return [copy, logs]
    }

    private func toggleDetail(_ key: String) {
        if openDetails.remove(key) == nil { openDetails.insert(key) }
        layoutPage()
    }

    // MARK: - Estado

    var isStreaming: Bool { activeStream }

    var statusPill: (title: String, tone: Tone) {
        if hasMissingPermissions { return ("⚠ Permissões \(2 - missingCount)/2", permissionStatus.capture ? .warn : .err) }
        if process == nil { return ("⏸ Pausado", .mute) }
        if hasPendingRequest { return ("● PIN pendente · 2/2", .warn) }
        if activeStream { return ("● Em sessão · 2/2", .info) }
        return ("● Recebendo conexões · 2/2", .ok)
    }

    var statusSentence: String {
        if hasMissingPermissions {
            return permissionStatus.capture ? "Dá para ver a tela, mas não controlar este computador."
                : "Clientes conectam, mas não recebem imagem até você liberar."
        }
        if process == nil { return "Novos pedidos são recusados até você retomar." }
        if hasPendingRequest { return "Um aparelho está pedindo acesso: confira o PIN." }
        if activeStream { return "Este Mac está transmitindo." }
        return "Clientes pareados já podem conectar."
    }

    var statusMessage: String { state.stringValue }

    func toggleSharing() { toggle() }

    private func refreshHostChrome() {
        let pairing = pinRequestPending || !code.stringValue.isEmpty
        if pairing {
            hostBadge.stringValue = "● PIN pendente"
            hostBadge.textColor = Theme.warn.color
        } else if !permissionStatus.capture {
            hostBadge.stringValue = "● Gravação de Tela pendente"
            hostBadge.textColor = Theme.err.color
        } else if !permissionStatus.input {
            hostBadge.stringValue = "● Somente visualização (sem Acessibilidade)"
            hostBadge.textColor = Theme.warn.color
        } else if activeStream {
            hostBadge.stringValue = "● Em sessão"
            hostBadge.textColor = Theme.info.color
        } else if process != nil {
            hostBadge.stringValue = "● Recebendo conexões"
            hostBadge.textColor = Theme.ok.color
        } else {
            hostBadge.stringValue = "● Pausado"
            hostBadge.textColor = Theme.muted.color
        }
        setHostPwBtn.title = hostPasswordSet ? "Alterar senha…" : "Definir senha…"
        let pill = statusPill
        permissionsButton.title = pill.title
        permissionsButton.tone = pill.tone
        permissionsButton.toolTip = statusSentence
        permissionsButton.setAccessibilityLabel(pill.title)
        start.title = process != nil ? "Pausar Host" : "Retomar Host"
        start.symbolName = process != nil ? "pause" : "play"
        start.toolTip = start.title
        start.setAccessibilityLabel(start.title)
        layoutPage()
        onStatusChanged?()
    }

    // MARK: - Layout da página

    private func place(_ view: NSView, _ frame: NSRect) {
        view.frame = frame
        view.isHidden = false
    }

    private func note(_ text: String, _ frame: NSRect, _ size: CGFloat = 13, _ weight: NSFont.Weight = .regular,
                      _ color: NSColor? = nil) {
        let label = UI.wrapping(text, size, weight, color)
        label.frame = frame
        pageBackdrop.addSubview(label)
    }

    func layoutPage() {
        guard pageReady else { return }
        pageBackdrop.subviews.forEach { $0.removeFromSuperview() }
        persistentControls.forEach { $0.isHidden = true }
        let width = page.bounds.width
        let x: CGFloat = 16
        let w = width - 32
        var y: CGFloat = 16

        permScreenBtn.kind = .primary
        permAccessBtn.kind = permissionStatus.capture ? .primary : .normal
        permScreenBtn.frame = NSRect(x: x, y: y, width: permScreenBtn.intrinsicContentSize.width, height: 26)
        permAccessBtn.frame = NSRect(x: x, y: y + 40, width: permAccessBtn.intrinsicContentSize.width, height: 26)
        permRecheckBtn.frame = NSRect(x: x, y: y + 80, width: permRecheckBtn.intrinsicContentSize.width, height: 26)
        permRelaunchBtn.frame = NSRect(x: x, y: y + 120, width: permRelaunchBtn.intrinsicContentSize.width, height: 26)

        if permOpen { y += layoutPermissionCard(x, y, w) + 14 }
        if hasHostAlert { y += layoutHostAlert(x, y, w) + 14 }
        if pinRequestPending { y += layoutPairing(x, y, w) + 14 } else { y += layoutActivity(x, y, w) + 14 }

        let two = w >= 640
        let gap: CGFloat = 16
        let leftW = two ? floor((w - gap) / 2.05) : w
        let rightW = two ? w - gap - leftW : w
        let leftEnd = layoutAddresses(x, y, leftW)
        let rightEnd = layoutDevices(two ? x + leftW + gap : x, two ? y : leftEnd + 14, rightW)
        y = max(leftEnd, rightEnd) + 16

        let minimum = page.enclosingScrollView?.contentSize.height ?? (page.superview?.bounds.height ?? 688)
        page.setFrameSize(NSSize(width: width, height: max(minimum, y)))
        pageBackdrop.frame = page.bounds
    }

    private func layoutPermissionCard(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat) -> CGFloat {
        let granted = permissionStatus.allGranted
        var spec = AlertCardSpec(tone: permissionTone, title: permissionTitle, code: permissionCode)
        if granted {
            spec.onClose = { [weak self] in self?.permOpenChoice = false; self?.layoutPage() }
        } else {
            spec.step = permissionStep
            spec.actions = [permRecheckBtn]
            spec.detail = permissionTrace
            spec.detailNote = "Se o macOS pedir, reabra o Stream para reler as permissões."
            spec.detailButtons = [permRelaunchBtn] + reportButtons("perm") { [weak self] in self?.permissionReportText ?? "" }
            spec.expanded = openDetails.contains("perm")
            spec.onToggle = { [weak self] in self?.toggleDetail("perm") }
        }
        return AlertCard.add(spec, to: pageBackdrop, x: x, y: y, width: w) { [self] top, left, inner in
            var cy = top
            let rows: [(String, String, Bool, Btn)] = [
                ("Gravação de Tela", "Necessária para transmitir a tela deste Mac.", permissionStatus.capture, permScreenBtn),
                ("Acessibilidade", "Necessária para controlar mouse e teclado.", permissionStatus.input, permAccessBtn)
            ]
            for (index, row) in rows.enumerated() {
                if index > 0 { pageBackdrop.addSubview(UI.line(NSRect(x: left, y: cy, width: inner, height: 1))) }
                let badge = Chip(row.2 ? "✓ Autorizada" : "⚠ Pendente", .badge(row.2 ? .ok : (index == 0 ? .err : .warn)))
                let buttonW: CGFloat = row.2 ? 0 : row.3.intrinsicContentSize.width + 8
                let badgeW = badge.frame.width
                let textW = inner - badgeW - buttonW - 12
                note(row.0, NSRect(x: left, y: cy + 5, width: textW, height: 17), 13, .semibold)
                note(row.1, NSRect(x: left, y: cy + 22, width: textW, height: 15), 11.5, .regular, Theme.muted.color)
                badge.setFrameOrigin(NSPoint(x: left + inner - buttonW - badgeW, y: cy + 11))
                pageBackdrop.addSubview(badge)
                if !row.2 {
                    place(row.3, NSRect(x: left + inner - buttonW + 8, y: cy + 8, width: buttonW - 8, height: 26))
                }
                cy += 42
            }
            if !granted {
                let h = UI.height(permissionConsequence, UI.font(13), width: inner)
                note(permissionConsequence, NSRect(x: left, y: cy + 2, width: inner, height: h))
                cy += h + 2
            }
            return cy - top
        }
    }

    private func layoutHostAlert(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat) -> CGFloat {
        let permission = hostAlertCode.hasPrefix("permission") || hostAlertCode.hasPrefix("capture")
        var spec = AlertCardSpec(tone: hostAlertIsError ? .err : .warn,
                                 title: hostAlertIsError ? "Erro no Host" : "Aviso do Host",
                                 code: hostAlertCode, body: hostAlertMessage)
        if permission {
            spec.actions = [Btn("Abrir Ajustes", .primary, .small, onClick: { [weak self] in
                guard let self else { return }
                if self.hostAlertMessage.contains("Acessibilidade") && self.permissionStatus.capture { self.openAccessibilitySettings() }
                else { self.openScreenCaptureSettings() }
            })]
        } else if process == nil {
            spec.actions = [Btn("Retomar", .primary, .small, onClick: { [weak self] in
                self?.dismissHostAlert()
                self?.toggleSharing()
            })]
        }
        let trace = lastHostStderr.isEmpty ? hostAlertMessage : lastHostStderr
        spec.detail = trace
        let message = hostAlertMessage, code = hostAlertCode
        spec.detailButtons = reportButtons("alert") { "Stream · Host [\(code)]\n\(message)\n\(trace)" }
        spec.expanded = openDetails.contains("alert")
        spec.onToggle = { [weak self] in self?.toggleDetail("alert") }
        spec.onClose = { [weak self] in self?.dismissHostAlert() }
        return AlertCard.add(spec, to: pageBackdrop, x: x, y: y, width: w)
    }

    private func layoutActivity(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat) -> CGFloat {
        let live = activeStream
        let card = Surface(frame: .zero, fill: live ? Theme.info.alpha(0.09) : nil,
                           border: live ? Theme.info.alpha(0.55) : Theme.line.color, radius: Theme.radiusSmall)
        pageBackdrop.addSubview(card)
        let left = x + 12, inner = w - 24
        var cy = y + 9
        hostBadge.font = UI.font(11.5, .semibold)
        hostBadge.alignment = .left
        place(hostBadge, NSRect(x: left, y: cy, width: inner, height: 16))
        cy += 19
        place(state, NSRect(x: left, y: cy, width: inner, height: 34))
        cy += 37

        let hasLegacy = !code.stringValue.isEmpty
        let canControl = fullDesktopControl || application?.isTerminated == false
        if hasLegacy && canControl {
            caption.frame = NSRect(x: left, y: cy, width: inner, height: 20)
            place(allowControl, NSRect(x: left, y: cy, width: max(allowControl.fittingSize.width, 260), height: 22))
        } else {
            place(caption, NSRect(x: left, y: cy, width: inner, height: 20))
            allowControl.frame = NSRect(x: left, y: cy, width: max(allowControl.fittingSize.width, 260), height: 22)
        }
        cy += 24

        if !adjustment.stringValue.isEmpty {
            place(adjustment, NSRect(x: left, y: cy, width: inner, height: 34))
            cy += 38
        } else {
            adjustment.frame = NSRect(x: left, y: cy, width: inner, height: 34)
        }

        let showReceive = incoming != nil
        let showSend = destination != nil
        if hasLegacy || showReceive || showSend || preview.image != nil {
            var bx = left
            if preview.image != nil {
                place(preview, NSRect(x: bx, y: cy, width: 82, height: 46))
                bx += 90
            }
            let rowH: CGFloat = preview.image != nil ? 46 : 34
            if hasLegacy {
                place(code, NSRect(x: bx, y: cy, width: 150, height: 34))
                bx += 158
                for button in [approve, deny] {
                    let size = button.intrinsicContentSize
                    place(button, NSRect(x: bx, y: cy + 4, width: size.width, height: 26))
                    bx += size.width + 8
                }
            }
            var right = left + inner
            if showSend {
                let size = send.intrinsicContentSize
                right -= size.width
                place(send, NSRect(x: right, y: cy + 4, width: size.width, height: 26))
                right -= 8
            }
            if showReceive {
                let size = receive.intrinsicContentSize
                right -= size.width
                place(receive, NSRect(x: right, y: cy + 4, width: size.width, height: 26))
            }
            cy += rowH + 4
        }
        cy += 4
        card.frame = NSRect(x: x, y: y, width: w, height: cy - y)
        return cy - y
    }

    private func layoutPairing(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat) -> CGFloat {
        let card = Surface(frame: .zero, fill: Theme.panel2.color, border: Theme.line.color, radius: Theme.radius)
        pageBackdrop.addSubview(card)
        let left = x + 16, inner = w - 32
        var cy = y + 14
        place(pinTitle, NSRect(x: left, y: cy, width: inner, height: 18))
        cy += 24
        place(pinHint, NSRect(x: left, y: cy, width: inner, height: 17))
        cy += 26
        place(pinField, NSRect(x: left, y: cy, width: 150, height: 44))
        cy += 52
        place(state, NSRect(x: left, y: cy, width: inner, height: 34))
        cy += 40

        let columns = max(2, min(3, Int(inner / 170)))
        let cellW = floor((inner - CGFloat(columns - 1) * 6) / CGFloat(columns))
        for (index, entry) in pinPermButtons.enumerated() {
            let cellX = left + CGFloat(index % columns) * (cellW + 6)
            let cellY = cy + CGFloat(index / columns) * 38
            pageBackdrop.addSubview(Surface(frame: NSRect(x: cellX, y: cellY, width: cellW, height: 32),
                                            fill: Theme.panel.color, border: Theme.line.color, radius: Theme.radiusSmall))
            note(entry.0.title, NSRect(x: cellX + 9, y: cellY + 8, width: cellW - 56, height: 17))
            place(entry.0, NSRect(x: cellX + cellW - 45, y: cellY + 5, width: 36, height: 21))
        }
        cy += CGFloat((pinPermButtons.count + columns - 1) / columns) * 38 + 8

        let confirm = pinConfirm.intrinsicContentSize
        place(pinConfirm, NSRect(x: left, y: cy, width: confirm.width, height: 30))
        place(pinDeny, NSRect(x: left + confirm.width + 8, y: cy, width: pinDeny.intrinsicContentSize.width, height: 30))
        cy += 30 + 14
        card.frame = NSRect(x: x, y: y, width: w, height: cy - y)
        return cy - y
    }

    private func sectionHeader(_ text: String, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat) {
        let label = UI.sectionHeader(text)
        label.frame = NSRect(x: x + 2, y: y + 2, width: w - 4, height: 16)
        pageBackdrop.addSubview(label)
    }

    private func layoutAddresses(_ x: CGFloat, _ top: CGFloat, _ w: CGFloat) -> CGFloat {
        var y = top
        sectionHeader("Endereços deste Mac · aceita qualquer IP", x, y, w)
        y += 24

        let group = UI.card(.zero)
        pageBackdrop.addSubview(group)
        let inner = w - 26
        var cx = x + 13
        var cy = y + 11
        var chips = categorizedIPs.map { item -> (String, String) in (item.badge, item.address) }
        chips.append(("UDP", "4343"))
        for (tag, value) in chips {
            let chip = IPChip(tag: tag, value: value) { [weak self] in self?.copyAddress(tag, value) }
            chip.copied = copiedKey == "ip-" + value
            let chipW = min(inner, chip.intrinsicContentSize.width)
            if cx + chipW > x + 13 + inner { cx = x + 13; cy += 36 }
            chip.frame = NSRect(x: cx, y: cy, width: chipW, height: 29)
            pageBackdrop.addSubview(chip)
            cx += chipW + 7
        }
        cy += 29 + 11
        group.frame = NSRect(x: x, y: y, width: w, height: cy - y)
        y = cy + 10

        let password = UI.card(.zero)
        pageBackdrop.addSubview(password)
        var py = y + 11
        let title = "Senha permanente do host"
        let titleW = min(inner - 100, UI.width(title, UI.font(13, .semibold)) + 6)
        note(title, NSRect(x: x + 13, y: py + 2, width: titleW, height: 17), 13, .semibold)
        let badge = Chip(hostPasswordSet ? "Ativa" : "Desativada", .badge(hostPasswordSet ? .ok : .mute))
        badge.setFrameOrigin(NSPoint(x: x + 13 + titleW + 8, y: py))
        pageBackdrop.addSubview(badge)
        py += 24
        let hintH = max(36, UI.height(hostPwHint.stringValue, hostPwHint.font ?? UI.font(12), width: inner) + 4)
        place(hostPwHint, NSRect(x: x + 13, y: py, width: inner, height: hintH))
        py += hintH + 6
        setHostPwBtn.kind = hostPasswordSet ? .normal : .primary
        setHostPwBtn.reserve = ["Alterar senha…", "Definir senha…"]
        let setW = setHostPwBtn.intrinsicContentSize.width
        place(setHostPwBtn, NSRect(x: x + 13, y: py, width: setW, height: 26))
        clearHostPwBtn.frame = NSRect(x: x + 13 + setW + 7, y: py, width: clearHostPwBtn.intrinsicContentSize.width, height: 26)
        clearHostPwBtn.isHidden = !hostPasswordSet
        py += 26 + 12
        password.frame = NSRect(x: x, y: y, width: w, height: py - y)
        return py
    }

    private func copyAddress(_ tag: String, _ value: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(value, forType: .string)
        state.stringValue = tag == "UDP" ? "Porta UDP \(value) copiada." : "IP \(tag) (\(value)) copiado."
        flashCopied("ip-" + value)
    }

    // Linhas do registro de aparelhos; o popup `devices` é o modelo da seleção.
    private var deviceRows: [(index: Int, row: [String: String])] {
        devices.itemArray.enumerated().compactMap { index, item in
            (item.representedObject as? [String: String]).map { (index, $0) }
        }
    }

    private func deviceName(_ row: [String: String]) -> (name: String, identifier: String) {
        let id = row["id"] ?? ""
        let identifier = id == "mac-screen" ? "Principal" : String(id.suffix(6)).uppercased()
        let alias = UserDefaults.standard.string(forKey: aliasKey(row))
        return (alias ?? row["name"].flatMap { $0.isEmpty ? nil : $0 } ?? identifier, identifier)
    }

    private func toggleDeviceDetail(_ index: Int, _ id: String) {
        expandedDevice = expandedDevice == id ? nil : id
        devices.selectItem(at: index)
        syncPeerPermissionButtons()
        layoutPage()
    }

    private func toggleDevicePermission(_ index: Int, _ bit: UInt32) {
        devices.selectItem(at: index)
        syncPeerPermissionButtons()
        guard let button = peerPermButtons.first(where: { $0.1 == bit })?.0 else { return }
        button.state = button.state == .on ? .off : .on
        peerPermissionChanged()
    }

    private func layoutDevices(_ x: CGFloat, _ top: CGFloat, _ w: CGFloat) -> CGFloat {
        var y = top
        sectionHeader("Dispositivos pareados", x, y, w)
        y += 24
        let group = UI.card(.zero)
        pageBackdrop.addSubview(group)
        let rows = deviceRows
        var cy = y + 1
        if rows.isEmpty {
            let message = devices.numberOfItems == 0 ? "Carregando registros…" : (devices.title + ".")
            let text = rosterReady || devices.numberOfItems == 0 ? message : "Registros indisponíveis. Confira as Chaves e reabra o Stream."
            let h = UI.height(text, UI.font(12.5), width: w - 26)
            note(text, NSRect(x: x + 13, y: cy + 12, width: w - 26, height: h), 12.5, .regular, Theme.muted.color)
            cy += h + 24
        }
        let selectedIndex = devices.indexOfSelectedItem
        for (position, entry) in rows.enumerated() {
            if position > 0 { pageBackdrop.addSubview(UI.line(NSRect(x: x + 1, y: cy, width: w - 2, height: 1))); cy += 1 }
            let row = entry.row
            let id = row["id"] ?? ""
            let (name, identifier) = deviceName(row)
            let profile = row["profile"] ?? ""
            let role = profile == "Desktop" ? "Controle completo" : (profile == "Mouse" ? "Somente mouse" : "Somente visualizar")
            let mask = Self.parsePerms(row["perms"], profile: row["profile"])
            let iconsW: CGFloat = 6 * 24 + 5 * 2
            let wrap = w < iconsW + 190
            let main = DeviceButton(name: name, detail: role + " · " + identifier, symbol: "laptopcomputer.and.iphone") { [weak self] in
                self?.toggleDeviceDetail(entry.index, id)
            }
            main.toolTip = id
            main.frame = NSRect(x: x + 5, y: cy + 5, width: wrap ? w - 10 : w - iconsW - 22, height: 36)
            pageBackdrop.addSubview(main)
            var ix = wrap ? x + 40 : x + w - 9 - iconsW
            let iy = wrap ? cy + 43 : cy + 11
            let icons: [(String, String, UInt32)] = [
                ("Controle", "computermouse", Self.permControl), ("Mic", "mic", Self.permMicrophone),
                ("Webcam", "video", Self.permWebcam), ("Clipboard", "doc.on.clipboard", Self.permClipboard),
                ("Monitor Virtual", "display", Self.permDisplay), ("Apps", "square.grid.2x2", Self.permApps)
            ]
            for (label, symbol, bit) in icons {
                let on = mask & bit != 0
                let button = PermIcon("\(label): \(on ? "permitido" : "bloqueado")", .icon, onClick: { [weak self] in
                    self?.toggleDevicePermission(entry.index, bit)
                })
                button.symbolName = symbol
                button.selected = on
                button.toolTip = "\(label): \(on ? "permitido · clique para bloquear" : "bloqueado · clique para permitir")"
                button.setAccessibilityLabel(button.title + " — " + name)
                button.frame = NSRect(x: ix, y: iy, width: 24, height: 24)
                pageBackdrop.addSubview(button)
                ix += 26
            }
            cy += wrap ? 74 : 46
            if expandedDevice == id && selectedIndex == entry.index {
                note(identifier + " · " + role, NSRect(x: x + 13, y: cy, width: w - 26, height: 15), 11.5, .regular, Theme.muted.color)
                cy += 20
                var px = x + 13
                for (button, _) in peerPermButtons {
                    let size = button.intrinsicContentSize
                    if px + size.width > x + w - 13 { px = x + 13; cy += 31 }
                    place(button, NSRect(x: px, y: cy, width: size.width, height: 26))
                    px += size.width + 5
                }
                cy += 34
                let renameW = rename.intrinsicContentSize.width
                place(rename, NSRect(x: x + 13, y: cy, width: renameW, height: 26))
                place(revoke, NSRect(x: x + 13 + renameW + 7, y: cy, width: revoke.intrinsicContentSize.width, height: 26))
                cy += 36
            }
        }
        cy += 1
        group.frame = NSRect(x: x, y: y, width: w, height: cy - y)
        return cy
    }

    var pairedDevices: [(id: String, name: String)] {
        deviceRows.map { ($0.row["id"] ?? "", deviceName($0.row).name) }
    }

    func revealDevice(_ id: String) {
        guard let entry = deviceRows.first(where: { $0.row["id"] == id }) else { return }
        expandedDevice = id
        devices.selectItem(at: entry.index)
        syncPeerPermissionButtons()
        layoutPage()
    }

    // Só para os testes de interface: carrega linhas no registro e expande a primeira.
    func showDevicesForTesting(_ rows: [[String: String]]) {
        applyRoster(rows, version: refreshID)
        if let first = deviceRows.first {
            expandedDevice = first.row["id"]
            devices.selectItem(at: first.index)
        }
        layoutPage()
    }

    // MARK: - Ajustes do Host

    func layoutSettings(width: CGFloat? = nil) {
        guard pageReady else { return }
        let w = width ?? settingsHostView.bounds.width
        settingsHostView.subviews.forEach { $0.removeFromSuperview() }
        let popupW = max(190, min(280, w - 40))
        let switchSize = Switch.size
        virtualDisplayBadge.frame.size = virtualDisplayBadge.intrinsicContentSize
        let rows: [SettingRow] = [
            SettingRow("Monitor Virtual", "Clientes podem pedir um monitor só para eles.", control: virtualDisplayBadge,
                       size: NSSize(width: virtualDisplayBadge.intrinsicContentSize.width + 4, height: 17)),
            SettingRow("Monitor físico padrão", "Usado quando o cliente escolhe o monitor físico do Host.", control: display,
                       size: NSSize(width: popupW, height: 28)),
            SettingRow("Limite de bitrate", nil, control: maxBitrate, size: NSSize(width: popupW, height: 28)),
            SettingRow("Enviar áudio do sistema", nil, control: sound, size: switchSize),
            SettingRow("Saída da voz do cliente", nil, control: returnAudio, size: NSSize(width: popupW, height: 28)),
            SettingRow("Receber conexões ao abrir o app", nil, control: autoListen, size: switchSize),
            SettingRow("Permissão padrão ao parear", "Cada aparelho pode ser ajustado em Este Mac → Dispositivos pareados.",
                       control: defaultGrantPopup, size: NSSize(width: popupW, height: 28)),
            SettingRow("Escopo", "O que os clientes podem ver e controlar.", control: target, size: NSSize(width: popupW, height: 28)),
            SettingRow("Mostrar só o app selecionado", nil, control: isolate, size: switchSize),
            SettingRow("Aplicativos oferecidos ao cliente", "Exige o controle de um app, sem isolamento.", control: library,
                       size: NSSize(width: max(150, library.intrinsicContentSize.width), height: 30))
        ]
        let used = SettingsGroup.add(rows, to: settingsHostView, x: 0, y: 0, width: w)
        settingsHostView.setFrameSize(NSSize(width: w, height: used))
    }

    func makeSettingsView() -> NSView {
        settingsHostView
    }
    func setSettingsVisible(_ visible: Bool) {
        settingsVisible = visible
        if visible { layoutSettings() }
    }
    func focusPinField() {
        guard pinRequestPending, !settingsVisible else { return }
        activeWindow.makeFirstResponder(pinField)
    }
    var pinEntryView: NSView { pinField }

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
        layoutPage()
    }

    private let display: NSPopUpButton = Popup()
    static let maxBitrateOptions: [(title: String, kbps: Int)] = [
        ("Sem limite (até 500 Mbps)", 0),
        ("150 Mbps", 150000),
        ("50 Mbps", 50000),
        ("25 Mbps", 25000),
        ("12 Mbps", 12000)
    ]
    private let maxBitrate: NSPopUpButton = Popup()
    private let adjustment = NSTextField(wrappingLabelWithString: "")
    private var sessionTarget: Int?
    private var sessionMaxKbps: Int = 100_000

    private var adjustingSession = false

    private func resetAdjustment(active: Bool = false) {
        sessionTarget = active ? 12000 : nil
        sessionMaxKbps = active ? 12000 : 100_000
        adjustingSession = false
        adjustment.isHidden = true
        adjustment.stringValue = ""
        layoutPage()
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
        adjustment.stringValue = "Meta de vídeo nesta sessão · \(old) → \(next) kbps\n" + reason
        layoutPage()
    }

    private let isolate = Switch("Mostrar só o app selecionado")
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
        let canvas = Surface(frame: root.bounds, fill: Theme.canvas.color)
        canvas.autoresizingMask = [.width, .height]
        root.addSubview(canvas)
        page.frame = root.bounds
        root.addSubview(page)
        page.addSubview(pageBackdrop)

        let vdispAvailable = NSClassFromString("CGVirtualDisplay") != nil
        virtualDisplayBadge.stringValue = vdispAvailable ? "● Nativo do macOS disponível" : "○ Indisponível"
        virtualDisplayBadge.textColor = vdispAvailable ? Theme.ok.color : Theme.muted.color
        virtualDisplayBadge.font = UI.font(11.5, .semibold)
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
        configure.target = self; configure.action = #selector(setPassword)
        target.target = self; target.action = #selector(updateOptions)
        isolate.target = self; isolate.action = #selector(updateOptions)
        sound.target = self; sound.action = #selector(updateOptions)
        text.target = self; text.action = #selector(updateOptions)
        camera.target = self; camera.action = #selector(updateOptions)
        autoListen.target = self; autoListen.action = #selector(updateOptions)
        defaultGrantControl.target = self; defaultGrantControl.action = #selector(updateOptions)
        devices.target = self; devices.action = #selector(selectedDeviceChanged)
        for (btn, _) in peerPermButtons {
            btn.setButtonType(.pushOnPushOff)
            btn.target = self
            btn.action = #selector(peerPermissionChanged)
            btn.isEnabled = false
        }

        caption.textColor = Theme.muted.color
        caption.font = UI.font(11.5, .medium)
        state.textColor = Theme.text.color
        state.font = UI.font(12.5, .medium)
        state.maximumNumberOfLines = 2
        adjustment.font = UI.font(11.5, .medium)
        adjustment.textColor = Theme.info.color
        adjustment.maximumNumberOfLines = 0
        adjustment.setAccessibilityLabel("Ajuste automático de vídeo")
        hostPwHint.font = UI.font(12)
        hostPwHint.textColor = Theme.muted.color
        hostPwHint.maximumNumberOfLines = 0
        hostPwHint.lineBreakMode = .byWordWrapping
        hostPwHint.usesSingleLineMode = false
        pinTitle.font = UI.font(13, .semibold)
        pinTitle.textColor = Theme.text.color
        pinTitle.lineBreakMode = .byTruncatingTail
        pinHint.font = UI.font(12)
        pinHint.textColor = Theme.muted.color
        pinField.font = .monospacedDigitSystemFont(ofSize: 24, weight: .semibold)
        pinField.placeholderString = "0000"
        pinField.alignment = .center
        pinField.setAccessibilityLabel("PIN de 4 dígitos do cliente")
        pinField.target = self; pinField.action = #selector(confirmPin)
        for (btn, _) in pinPermButtons {
            btn.state = .on
            btn.target = self
            btn.action = #selector(pinPermissionToggled)
        }
        code.font = .monospacedDigitSystemFont(ofSize: 26, weight: .semibold)
        code.textColor = Theme.accent.color
        preview.imageScaling = .scaleProportionallyUpOrDown

        for (button, action) in [
            (permScreenBtn, #selector(openScreenCaptureSettings)), (permAccessBtn, #selector(openAccessibilitySettings)),
            (permRecheckBtn, #selector(recheckPermissions)), (permRelaunchBtn, #selector(relaunchStreamApp)),
            (setHostPwBtn, #selector(setPassword)), (clearHostPwBtn, #selector(clearHostPassword)),
            (pinConfirm, #selector(confirmPin)), (pinDeny, #selector(denyPin)),
            (approve, #selector(answer(_:))), (deny, #selector(answer(_:))),
            (start, #selector(toggle)), (revoke, #selector(remove)), (rename, #selector(renameDevice)),
            (library, #selector(chooseApps)), (send, #selector(sendText)), (receive, #selector(receiveText))
        ] as [(NSButton, Selector)] {
            button.target = self
            button.action = action
        }
        permissionsButton.target = self
        permissionsButton.action = #selector(pillClicked)
        rename.isEnabled = false
        allowControl.toolTip = "O vínculo permite controlar o app escolhido no Mac também em sessões futuras. Para retirar esse acesso, revogue o vínculo."

        for control in persistentControls { page.addSubview(control) }
        pageReady = true

        loadPersistedSettings()
        refreshLocalIPs()
        window.center()
        clear()
        refreshPermissionStatus()
        layoutSettings()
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
        expiration = Timer.scheduledTimer(withTimeInterval: 1.5, repeats: false) { [weak self] _ in self?.preview.image = nil; self?.layoutPage() }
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
            self.board.clearContents()
            self.board.setString(value, forType: .string)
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
        layoutSettings()
        restartIfIdle()
    }

    // A janela do app assume a página; a janela própria fica só para uso isolado.
    func embed(in container: NSView, ownerWindow: NSWindow) {
        embeddedWindow = ownerWindow
        page.removeFromSuperview()
        page.frame = container.bounds
        container.addSubview(page)
        layoutPage()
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
                    self.layoutSettings()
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
            state.stringValue = autoListen.state == .on ? "Pronto para receber conexões automaticamente." : "Toque em Retomar para receber conexões."
            refresh()
            refreshHostPasswordStatus()
            layoutSettings()
        }
    }

    func startListeningIfIdle() {
        guard process == nil, autoListen.state == .on, permissionProvider().capture else { return }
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
        guard permissionStatus.capture else {
            state.stringValue = "Permita a Gravação de Tela e clique em Retomar Host."
            requestPermissionGuide?()
            return
        }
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
        // Preserve the selected capture scope even when remote input is disabled.
        if !permissionStatus.input {
            e["STREAM_DEFAULT_GRANT"] = "view"
            e["STREAM_INPUT"] = "0"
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
        permissionWatch = PermissionWatch(control: e["STREAM_INPUT"] == "1")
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

    /// What the lines "notice N" mean. They match `Notice` in desktop/src/notice.rs.
    static let notices = [
        "16": "Grande demais para copiar (limite de 3,9 MB)",
        "17": "Só dá para copiar um arquivo por vez",
        "18": "Atualize o Stream no outro computador para copiar textos grandes",
        "19": "Microfone desconectado",
        "20": "Microfone de volta"
    ]
    static let pngSig = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
    static func longText(_ bytes: Data) -> String? {
        guard (1...3_900_000).contains(bytes.count), !bytes.contains(0) else { return nil }
        return String(data: bytes, encoding: .utf8)
    }
    /// The two forms of one copy.
    private static func textAndImage(_ raw: Data) -> (text: String, png: Data)? {
        guard raw.count >= 5 else { return nil }
        let size = raw[1..<5].reduce(0) { $0 << 8 | Int($1) }
        guard size <= raw.count - 5, let text = longText(raw[5..<(5 + size)]) else { return nil }
        let png = Data(raw[(5 + size)...])
        return png.count >= 8 && png.starts(with: pngSig) ? (text, png) : nil
    }
    static func applyRichClipboard(_ raw: Data, to board: NSPasteboard) -> String? {
        guard raw.count >= 2, raw.count <= 4 * 1024 * 1024 else { return nil }
        if raw[0] == 3 {
            guard let text = longText(raw.dropFirst()) else { return nil }
            board.clearContents()
            board.setString(text, forType: .string)
            return "Texto recebido na área de transferência."
        }
        if raw[0] == 4 {
            guard let both = textAndImage(raw) else { return nil }
            board.clearContents()
            board.setString(both.text, forType: .string)
            board.setData(both.png, forType: .png)
            return "Texto e imagem recebidos na área de transferência."
        }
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
        handle(line)
        // Quadros da prévia chegam várias vezes por segundo: só o primeiro muda o layout.
        if !line.hasPrefix("extra 2 ") || preview.isHidden { layoutPage() }
    }

    private func handle(_ line: String) {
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
            showHostAlert(message, isError: kind != "accessibility", code: "permission-" + kind)
            refreshPermissionStatus()
            return
        }
        if line.hasPrefix("host-error ") {
            let rest = String(line.dropFirst("host-error ".count))
            let pair = rest.split(separator: " ", maxSplits: 1)
            let code = pair.first.map(String.init) ?? "error"
            let human = pair.count > 1 ? String(pair[1]) : "Erro no host (\(code))."
            state.stringValue = human
            showHostAlert(human, isError: true, code: code)
            return
        }
        if line.hasPrefix("host-warning ") {
            let rest = String(line.dropFirst("host-warning ".count))
            let pair = rest.split(separator: " ", maxSplits: 1)
            let code = pair.first.map(String.init) ?? "warning"
            let human = pair.count > 1 ? String(pair[1]) : "Aviso no host (\(code))."
            showHostAlert(human, isError: false, code: code)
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
        if line == "sound-capture-unavailable" { state.stringValue = "O som do computador não está sendo enviado. Confira o dispositivo de som."; return }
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
            if parts[1] == "32", destination != nil {
                // Text is reviewed before it replaces what was copied, whatever its size. The image
                // that comes with it goes in right away, like one that comes alone.
                var value: String?, direct: Data? = data
                if data.first == 3 {
                    value = Self.longText(data.dropFirst()); direct = nil
                } else if data.first == 4 {
                    let both = Self.textAndImage(data)
                    value = both?.text; direct = both.map { Data([1]) + $0.png }
                }
                if let value { incoming = value; receive.isHidden = false }
                if let direct, let msg = Self.applyRichClipboard(direct, to: board) { state.stringValue = msg }
            }
            return
        }
        if parts.count == 2, parts[0] == "notice" {
            if let text = Self.notices[String(parts[1])] { state.stringValue = text }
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
            showHostAlert(msg, isError: true, code: "capture-failed")
        }
    }
}
