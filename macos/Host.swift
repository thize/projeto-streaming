import Cocoa
import Darwin
import Security
import UniformTypeIdentifiers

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
    private let returnAudio = NSPopUpButton()
    private let access = NSPopUpButton()
    private let configure = NSButton(title:"Definir senha…", target:nil, action:nil)
    private var temporary = ""
    private var guest: Bool { access.indexOfSelectedItem > 0 }
    private var fixed: Bool { access.indexOfSelectedItem == 2 }
    private var keyQuery: [String:Any] {
        [kSecClass as String:kSecClassGenericPassword, kSecAttrService as String:"local.stream.guest.v1", kSecAttrAccount as String:"viewer"]
    }
    private func savedPassword() -> String? {
        var q = keyQuery
        q[kSecReturnData as String] = true
        var value: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary,&value) == errSecSuccess, let data = value as? Data else { return nil }
        return String(data:data,encoding:.utf8)
    }
    @objc private func setPassword() {
        guard process == nil else { return }
        let alert = NSAlert()
        alert.messageText = "Senha permanente para visualização"
        alert.informativeText = "Use de 12 a 128 caracteres ASCII sem espaços. A senha fica nas Chaves deste Mac. Só funciona ao compartilhar com essa opção."
        let field = NSSecureTextField(frame:NSMakeRect(0,0,320,26))
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle:"Salvar")
        alert.addButton(withTitle:"Cancelar")
        alert.addButton(withTitle:"Apagar senha")
        let choice = alert.runModal()
        if choice == .alertThirdButtonReturn {
            state.stringValue = SecItemDelete(keyQuery as CFDictionary) == errSecSuccess ? "Senha apagada." : "Não foi possível apagar a senha."
            return
        }
        guard choice == .alertFirstButtonReturn else { return }
        let bytes = Data(field.stringValue.utf8)
        guard (12...128).contains(bytes.count), bytes.allSatisfy({ (33...126).contains($0) }) else {
            state.stringValue = "Use de 12 a 128 caracteres ASCII sem espaços."; return
        }
        var q = keyQuery
        q[kSecValueData as String] = bytes
        q[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        var status = SecItemAdd(q as CFDictionary,nil)
        if status == errSecDuplicateItem {
            status = SecItemUpdate(keyQuery as CFDictionary,[kSecValueData as String:bytes] as CFDictionary)
        }
        state.stringValue = status == errSecSuccess ? "Senha salva nas Chaves." : "Não foi possível salvar nas Chaves."
    }
    private func rotate() {
        let alphabet = Array("ABCDEFGHJKLMNPQRSTUVWXYZ23456789")
        temporary = String((0..<12).map { _ in alphabet.randomElement()! })
        try? pipe?.write(contentsOf: Data((temporary+"\n").utf8))
    }
    struct PermissionWatch {
        let control: Bool
        private var hadCapture = false
        private var hadInput = false

        init(control: Bool) { self.control = control }

        mutating func check(capture: Bool, input: Bool) -> String? {
            // The helper may request access only after a client connects.
            if hadCapture && !capture { return "Gravação de Tela" }
            if control && hadInput && !input { return "Acessibilidade" }
            hadCapture = capture
            hadInput = input
            return nil
        }
    }

    private var permissionTimer: Timer?
    private var permissionWatch = PermissionWatch(control: false)

    @objc private func checkPermissions() {
        guard let lost = permissionWatch.check(capture: CGPreflightScreenCaptureAccess(),
                                               input: AXIsProcessTrusted()) else { return }
        stop()
        state.stringValue = "Compartilhamento interrompido. Abra Permissões e reative " + lost + "."
    }

    static func permissionReport(capture: Bool, input: Bool) -> String {
        let video = capture ? "Gravação de Tela disponível." :
            "Gravação de Tela sem autorização confirmada. Para transmitir uma tela ou um aplicativo, permita a captura para o Stream."
        let control = input ? "Acessibilidade disponível." :
            "Acessibilidade sem autorização confirmada. Para controlar um aplicativo em primeiro plano, permita o acesso para o Stream. Somente visualizar dispensa essa permissão."
        return [video,control,"Após alterar uma permissão, reabra o Stream se o macOS pedir. Para testar sem capturar a tela, use Criar sala e escolha uma demonstração."].joined(separator:"\n\n")
    }
    @objc private func showPermissions() {
        guard activeWindow.attachedSheet == nil else { return }
        let alert = NSAlert()
        alert.messageText = "Permissões deste Mac"
        alert.informativeText = Self.permissionReport(capture:CGPreflightScreenCaptureAccess(), input:AXIsProcessTrusted())
        alert.addButton(withTitle:"Fechar")
        alert.addButton(withTitle:"Gravação de Tela")
        alert.addButton(withTitle:"Acessibilidade")
        alert.beginSheetModal(for:activeWindow) { [weak self] choice in
            let section: String
            switch choice {
            case .alertSecondButtonReturn: section = "Privacy_ScreenCapture"
            case .alertThirdButtonReturn: section = "Privacy_Accessibility"
            default: return
            }
            if let url = URL(string:"x-apple.systempreferences:com.apple.preference.security?"+section),
               NSWorkspace.shared.open(url) { return }
            self?.state.stringValue = "Abra Ajustes do Sistema e escolha Privacidade e Segurança."
        }
    }
    private let roomButton = NSButton(title:"Criar sala…",target:nil,action:nil)
    private var room: RoomPanel?
    @objc private func createRoom() {
        guard rosterReady, process == nil, activeWindow.attachedSheet == nil,
              let ip = address.titleOfSelectedItem,
              let monitor = display.selectedItem?.representedObject as? NSNumber else { return }
        let choices = devices.itemArray.compactMap { item -> RoomPanel.Device? in
            guard let row = item.representedObject as? [String:String], let id = row["id"] else { return nil }
            return RoomPanel.Device(id:id,label:item.title,control:row["profile"]=="Desktop")
        }
        let sheet = RoomPanel(devices:choices,address:ip,display:monitor.stringValue,name:display.titleOfSelectedItem ?? "Tela",
                              apps:target.itemArray.compactMap { $0.representedObject as? NSRunningApplication },
                              executable:executable,environment:env)
        room = sheet
        sheet.present(on:activeWindow)
    }
    private let address = NSPopUpButton()
    private let target = NSPopUpButton()
    private let text = NSButton(checkboxWithTitle: "Trocar texto", target: nil, action: nil)
    private let send = NSButton(title: "Enviar texto", target: nil, action: nil)
    private let receive = NSButton(title: "Ver texto", target: nil, action: nil)
    private var nonce: String?
    private var incoming: String?
    private let sound = NSButton(checkboxWithTitle: "Incluir áudio do sistema", target: nil, action: nil)
    private let state = NSTextField(wrappingLabelWithString: "")
    private let code = NSTextField(labelWithString: "")
    private let start = NSButton(title: "Compartilhar", target: nil, action: nil)
    private let revoke = NSButton(title: "Revogar acesso", target: nil, action: nil)
    private let caption = NSTextField(wrappingLabelWithString: "A tela inteira será transmitida, salvo se limitar a imagem ao aplicativo. Controle apenas em primeiro plano.")
    private let allowControl = NSButton(checkboxWithTitle:"Registrar este aparelho com controle",target:nil,action:nil)
    private var requestDeadline: DispatchTime?
    private let approve = NSButton(title: "Registrar", target: nil, action: nil)
    private let deny = NSButton(title: "Recusar", target: nil, action: nil)
    private var service: NetService?
    private var process: Process?
    private var pipe: FileHandle?
    private var application: NSRunningApplication?
    private let writeQueue = DispatchQueue(label:"stream.host.commands")
    private let library = NSButton(title:"Escolher apps…", target:nil, action:nil)
    private let camera = NSButton(checkboxWithTitle:"Prévia da câmera", target:nil, action:nil)
    private let preview = NSImageView()
    private var expiration: Timer?
    private var urls: [URL] = []
    private let rename = NSButton(title:"Nome",target:nil,action:nil)
    private let devices = NSPopUpButton()
    private func aliasKey(_ row:[String:String]) -> String {
        "device-name." + (row["id"] ?? "") + "." + (row["revision"] ?? "")
    }
    @objc private func renameDevice() {
        guard rosterReady, let row = devices.selectedItem?.representedObject as? [String:String] else { return }
        let version = refreshID
        let alert = NSAlert()
        alert.messageText = "Nome local do aparelho"
        alert.informativeText = "O nome aparece só neste Mac. Apague o texto para restaurar o identificador."
        let field = NSTextField(frame:NSMakeRect(0,0,280,26))
        let key = aliasKey(row)
        field.stringValue = UserDefaults.standard.string(forKey:key) ?? ""
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle:"Salvar")
        alert.addButton(withTitle:"Cancelar")
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        guard stillSelected(row,version) else { return }
        let name = String(field.stringValue.trimmingCharacters(in:.whitespacesAndNewlines).prefix(24))
        if name.isEmpty { UserDefaults.standard.removeObject(forKey:key) }
        else { UserDefaults.standard.set(name,forKey:key) }
        refresh()
    }
    private let enroll = NSButton(checkboxWithTitle: "Registrar outro aparelho", target: nil, action: nil)
    private let display = NSPopUpButton()
    private let codec = NSPopUpButton()
    static let profiles: [(title: String, fps: Int, kbps: Int, height: Int)] = [
        ("Automático · 60 fps · até 12 Mbps", 60, 12000, 0),
        ("Economia · 720p · 30 fps · 4 Mbps", 30, 4000, 720),
        ("Equilibrado · 1080p · 60 fps · 8 Mbps", 60, 8000, 1080),
        ("Nativo · 120 fps · 25 Mbps", 120, 25000, 0),
        ("Rede limitada · 720p · 30 fps · 1,5 Mbps", 30, 1500, 720)
    ]
    private let quality = NSPopUpButton()
    private let adjustment = NSTextField(wrappingLabelWithString:"")
    private var sessionTarget: Int?
    private let hostTabs = NSSegmentedControl(labels: ["Este PC", "Acessos", "Vídeo e recursos"], trackingMode: .selectOne, target: nil, action: nil)
    private let hostBadge = NSTextField(labelWithString: "● Desligado")
    private let summaryAccess = NSTextField(labelWithString: "")
    private let summaryVideo = NSTextField(labelWithString: "")
    private let summaryExtras = NSTextField(labelWithString: "")
    private let footerHint = NSTextField(labelWithString: "Rede local · UDP 4343")
    private var tabGroups: [[NSView]] = [[], [], []]
    private var statusCard: HostSurface?

    private func resetAdjustment(active: Bool = false) {
        sessionTarget = active && quality.indexOfSelectedItem == 0 ? Self.profiles[0].kbps : nil
        adjustment.isHidden = true
        adjustment.stringValue = ""
        caption.frame = NSMakeRect(34, 196, 442, 50)
        state.frame = NSMakeRect(34, 124, 442, 68)
    }

    // apple.rs reports a new encoder target, not measured network throughput.
    private func showAdjustment(_ line: String) {
        let parts = line.split(separator:" ",maxSplits:2)
        guard let old = sessionTarget, parts.count == 3,
              let next = Int(parts[1]), (500...Self.profiles[0].kbps).contains(next) else { return }
        let reason: String
        switch parts[2] {
        case "perda ou fila persistente" where next < old:
            reason = "Redução por perda de pacotes ou fila persistente."
        case "seis amostras estáveis" where next > old:
            reason = "Aumento após seis amostras estáveis."
        default: return
        }
        sessionTarget = next
        caption.frame = NSMakeRect(34, 208, 442, 38)
        state.frame = NSMakeRect(34, 162, 442, 42)
        adjustment.stringValue = "Meta de vídeo nesta sessão · \(old) → \(next) kbps\n" + reason
        adjustment.isHidden = false
    }
    private let isolate = NSButton(checkboxWithTitle: "Mostrar só o aplicativo selecionado", target: nil, action: nil)
    private var refreshID = UUID()
    private var rosterReady = false
    private let executable = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
    private var env: [String:String] {
        var e = ProcessInfo.processInfo.environment.filter { !$0.key.hasPrefix("STREAM_") }
        e["PATH"] = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"
        return e
    }
    @objc private func switchHostTab() {
        let active = max(0, min(tabGroups.count - 1, hostTabs.selectedSegment))
        for (i, group) in tabGroups.enumerated() {
            let hide = i != active
            for view in group { view.isHidden = hide }
        }
    }
    @objc private func jumpToAccess() { hostTabs.selectedSegment = 1; switchHostTab() }
    @objc private func jumpToVideo() { hostTabs.selectedSegment = 2; switchHostTab() }

    private func refreshHostChrome() {
        let accessMode = access.titleOfSelectedItem ?? "Aparelhos registrados"
        let deviceLabel = devices.titleOfSelectedItem ?? "Sem registros"
        summaryAccess.stringValue = "Acesso: \(accessMode) · \(deviceLabel)"
        let profileLabel = quality.titleOfSelectedItem ?? ""
        let codecLabel = codec.titleOfSelectedItem ?? "H.264"
        summaryVideo.stringValue = "Vídeo: \(codecLabel) · \(profileLabel)"
        var extras = [String]()
        if sound.state == .on { extras.append("Áudio do sistema") }
        if text.state == .on { extras.append("Texto") }
        if camera.state == .on { extras.append("Prévia de câmera") }
        if returnAudio.indexOfSelectedItem > 0 { extras.append("Voz do aparelho") }
        if !urls.isEmpty { extras.append("\(urls.count) apps na biblioteca") }
        summaryExtras.stringValue = extras.isEmpty
            ? "Recursos opcionais: nenhum ativo"
            : "Ativos: " + extras.joined(separator: " · ")

        let ip = address.titleOfSelectedItem ?? "Rede local"
        footerHint.stringValue = "\(ip) · UDP 4343"
        let pairing = !code.stringValue.isEmpty
        statusCard?.fill = pairing ? HostTheme.accentSoft : HostTheme.soft
        statusCard?.border = pairing ? HostTheme.blue : HostTheme.line
        if pairing {
            hostBadge.stringValue = "● Aguardando código"
            hostBadge.textColor = HostTheme.blue
        } else if process != nil {
            hostBadge.stringValue = "● Compartilhando"
            hostBadge.textColor = HostTheme.ok
        } else {
            hostBadge.stringValue = "● Desligado"
            hostBadge.textColor = HostTheme.dim
        }
        start.bezelColor = process != nil ? .systemRed : HostTheme.blue
        onStatusChanged?()
    }

    private weak var embeddedWindow: NSWindow?
    private var activeWindow: NSWindow { embeddedWindow ?? window }
    var onStatusChanged: (() -> Void)?
    var onOpenRequested: (() -> Void)?
    var isSharing: Bool { process != nil }
    var hasPendingRequest: Bool { !code.stringValue.isEmpty }
    override init() {
        super.init()
        window.isReleasedWhenClosed = false
        window.title = "Compartilhar este Mac"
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

        // Header na linha y == 596 (exatamente 3 subviews diretas nessa coordenada).
        let title = NSTextField(labelWithString: "Este Mac")
        title.font = .systemFont(ofSize: 20, weight: .semibold)
        title.textColor = HostTheme.text
        let permissions = NSButton(title:"Permissões…",target:self,action:#selector(showPermissions))
        permissions.toolTip = "Verificar Gravação de Tela e Acessibilidade"
        roomButton.target = self
        roomButton.action = #selector(createRoom)

        hostTabs.selectedSegment = 0
        hostTabs.target = self
        hostTabs.action = #selector(switchHostTab)
        hostBadge.alignment = .right
        hostBadge.font = .systemFont(ofSize: 12, weight: .semibold)
        hostBadge.textColor = HostTheme.dim

        codec.addItems(withTitles:["H.264", "HEVC", "HEVC 10 bits"])
        codec.target = self; codec.action = #selector(updateOptions)
        quality.addItems(withTitles: Self.profiles.map(\.title))
        quality.target = self; quality.action = #selector(updateOptions)
        display.target = self; display.action = #selector(updateOptions)
        address.target = self; address.action = #selector(updateOptions)
        access.addItems(withTitles:["Aparelhos registrados", "Senha temporária · ver", "Senha permanente · ver"])
        access.target = self; access.action = #selector(updateOptions)
        configure.target = self; configure.action = #selector(setPassword)
        target.target = self; target.action = #selector(updateOptions)
        isolate.target = self; isolate.action = #selector(updateOptions)
        sound.target = self; sound.action = #selector(updateOptions)
        text.target = self; text.action = #selector(updateOptions)
        camera.target = self; camera.action = #selector(updateOptions)
        devices.target = self; devices.action = #selector(updateOptions)
        caption.textColor = HostTheme.dim
        caption.font = .systemFont(ofSize: 12)
        state.textColor = HostTheme.text
        state.font = .systemFont(ofSize: 12.5, weight: .medium)
        adjustment.font = .systemFont(ofSize:12,weight:.medium)
        adjustment.textColor = HostTheme.blue
        adjustment.setAccessibilityLabel("Ajuste automático de vídeo")
        adjustment.isHidden = true

        // Cards de cada aba (UX do Protótipo 1 + UI compacta do Protótipo 2).
        let pcCard1 = HostSurface(frame: NSMakeRect(20, 390, 470, 148), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        let pcCard2 = HostSurface(frame: NSMakeRect(20, 266, 470, 114), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        let pcTitle1 = label("Rede local e alvo", size: 13, weight: .semibold, color: HostTheme.text)
        let pcTitle2 = label("Resumo ativo", size: 13, weight: .semibold, color: HostTheme.text)
        let jumpAccess = NSButton(title: "Acessos →", target: self, action: #selector(jumpToAccess))
        let jumpVideo = NSButton(title: "Vídeo →", target: self, action: #selector(jumpToVideo))
        summaryAccess.font = .systemFont(ofSize: 12); summaryAccess.textColor = HostTheme.dim; summaryAccess.lineBreakMode = .byTruncatingTail
        summaryVideo.font = .systemFont(ofSize: 12); summaryVideo.textColor = HostTheme.dim; summaryVideo.lineBreakMode = .byTruncatingTail
        summaryExtras.font = .systemFont(ofSize: 11.5); summaryExtras.textColor = HostTheme.dim; summaryExtras.lineBreakMode = .byTruncatingTail

        let accCard1 = HostSurface(frame: NSMakeRect(20, 420, 470, 118), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        let accCard2 = HostSurface(frame: NSMakeRect(20, 266, 470, 144), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        let accTitle1 = label("Entrada sem registro ou por vínculo", size: 13, weight: .semibold, color: HostTheme.text)
        let accHint = NSTextField(wrappingLabelWithString: "Senhas de convidado liberam apenas visualização por sessão e não registram o aparelho.")
        accHint.font = .systemFont(ofSize: 11.5); accHint.textColor = HostTheme.dim
        let accTitle2 = label("Aparelhos registrados nas Chaves", size: 13, weight: .semibold, color: HostTheme.text)

        let vidCard1 = HostSurface(frame: NSMakeRect(20, 408, 470, 130), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        let vidCard2 = HostSurface(frame: NSMakeRect(20, 266, 470, 132), fill: HostTheme.card, border: HostTheme.line, radius: 9)
        let vidTitle1 = label("Tela e codificação", size: 13, weight: .semibold, color: HostTheme.text)
        let vidTitle2 = label("Áudio, câmera e texto", size: 13, weight: .semibold, color: HostTheme.text)

        footerHint.font = .systemFont(ofSize: 12)
        footerHint.textColor = HostTheme.dim

        let fixedRows: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (title, 20, 596, 150, 30), (permissions, 180, 596, 146, 32), (roomButton, 336, 596, 154, 32),
            (hostTabs, 20, 548, 326, 28), (hostBadge, 354, 552, 136, 20),
            (adjustment, 34, 118, 442, 40), (caption, 34, 196, 442, 50), (allowControl, 34, 204, 442, 28),
            (state, 34, 124, 442, 68), (preview, 34, 74, 100, 56),
            (code, 34, 76, 196, 38), (receive, 230, 78, 118, 32), (send, 354, 78, 124, 32),
            (deny, 244, 78, 104, 32), (approve, 354, 78, 124, 32),
            (footerHint, 20, 18, 276, 20), (start, 304, 12, 186, 32)
        ]
        let pcRows: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (pcCard1, 20, 390, 470, 148), (pcTitle1, 34, 512, 300, 18),
            (address, 32, 476, 446, 28), (target, 32, 442, 446, 28),
            (isolate, 34, 406, 254, 24), (library, 294, 402, 184, 30),
            (pcCard2, 20, 266, 470, 114), (pcTitle2, 34, 354, 260, 18),
            (summaryAccess, 34, 326, 326, 18), (jumpAccess, 366, 321, 112, 26),
            (summaryVideo, 34, 296, 326, 18), (jumpVideo, 366, 291, 112, 26),
            (summaryExtras, 34, 274, 444, 16)
        ]
        let accRows: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (accCard1, 20, 420, 470, 118), (accTitle1, 34, 512, 340, 18),
            (access, 32, 474, 286, 28), (configure, 324, 474, 154, 28),
            (accHint, 34, 432, 444, 34),
            (accCard2, 20, 266, 470, 144), (accTitle2, 34, 384, 320, 18),
            (devices, 32, 346, 224, 28), (enroll, 264, 348, 214, 24),
            (rename, 34, 286, 108, 32), (revoke, 150, 286, 168, 32)
        ]
        let vidRows: [(NSView, CGFloat, CGFloat, CGFloat, CGFloat)] = [
            (vidCard1, 20, 408, 470, 130), (vidTitle1, 34, 512, 300, 18),
            (display, 32, 474, 446, 28), (quality, 32, 432, 304, 28), (codec, 342, 432, 136, 28),
            (vidCard2, 20, 266, 470, 132), (vidTitle2, 34, 372, 300, 18),
            (returnAudio, 32, 336, 446, 28), (sound, 34, 304, 236, 24),
            (text, 280, 304, 198, 24), (camera, 34, 276, 236, 24)
        ]
        for (i, group) in [pcRows, accRows, vidRows].enumerated() {
            for (view, x, y, w, h) in group {
                view.frame = NSMakeRect(x, y, w, h)
                root.addSubview(view)
                tabGroups[i].append(view)
            }
        }
        for (view, x, y, w, h) in fixedRows {
            view.frame = NSMakeRect(x, y, w, h)
            root.addSubview(view)
        }

        code.font = .monospacedDigitSystemFont(ofSize: 26, weight: .semibold)
        code.textColor = HostTheme.blue
        approve.bezelColor = HostTheme.blue
        start.bezelColor = HostTheme.blue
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
        switchHostTab()
        window.center()
        clear()
        refreshHostChrome()
    }
    @objc private func chooseApps() {
        guard process == nil else { return }
        if !urls.isEmpty {
            identities.removeAll(); urls = []
            library.title = "Escolher apps…"
            refreshHostChrome()
            return
        }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.applicationBundle]
        panel.allowsMultipleSelection = true
        panel.directoryURL = URL(fileURLWithPath:"/Applications")
        panel.prompt = "Oferecer no celular"
        guard panel.runModal() == .OK else { return }
        let apps = panel.urls.map { $0.resolvingSymlinksInPath() }
        let selected = apps.compactMap(AppIdentity.init)
        guard selected.count == apps.count, Set(apps).count == apps.count, apps.count <= 24, apps.allSatisfy({ $0.isFileURL && $0.pathExtension == "app" && Bundle(url:$0)?.executableURL != nil }),
              let bytes = try? JSONEncoder().encode(apps.map { $0.lastPathComponent }), bytes.count <= 4096 else {
            state.stringValue = "Escolha até 24 aplicativos locais."; return
        }
        identities = selected
        urls = apps
        library.title = "Remover apps (\(urls.count))"
        refreshHostChrome()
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
        // A renewed channel invalidates every pending decision, even on nonce reuse.
        private(set) var generation = UUID()
        var nonce: String? { didSet { generation = UUID() } }
        var owned = [Int:AppInstance]()
        struct Request: Equatable {
            let nonce: String
            let generation: UUID
            let index: Int
            let close: Bool
            let instance: AppInstance?
        }
        func request(_ byte: Int, count: Int, running: [Int:AppInstance]) -> Request? {
            guard let nonce, (0..<24).contains(byte) || (32..<56).contains(byte) else { return nil }
            let index = byte % 32
            guard index < count else { return nil }
            return Request(nonce:nonce,generation:generation,index:index,close:byte >= 32,instance:running[index])
        }
        func available(_ request: Request, running: [Int:AppInstance]) -> Bool {
            guard generation == request.generation, nonce == request.nonce, request.instance == running[request.index] else { return false }
            return !request.close || (request.instance != nil && owned[request.index] == request.instance)
        }
        func permits(_ request: Request, confirmed: Bool, running: [Int:AppInstance]) -> Bool {
            confirmed && available(request,running:running)
        }
        mutating func recordLaunch(_ instance: AppInstance, at index: Int, started: Date) -> Bool {
            guard (0..<24).contains(index), instance.launched >= started else { return false }
            owned[index] = instance
            return true
        }
        mutating func snapshot(_ running: [Int:AppInstance], result: String = "state", index: Int = -1) -> AppState {
            owned = owned.filter { (0..<24).contains($0.key) && running[$0.key] == $0.value }
            return AppState(running:running.keys.filter { (0..<24).contains($0) }.sorted(),
                            owned:owned.keys.sorted(),result:result,index:index)
        }
    }
    private struct AppIdentity: Equatable {
        let bundle: String
        let executable: URL
        let device: UInt64
        let inode: UInt64

        init?(_ url: URL) {
            guard url.resolvingSymlinksInPath() == url, let app = Bundle(url:url),
                  let id = app.bundleIdentifier, let file = app.executableURL?.resolvingSymlinksInPath(),
                  file.path.hasPrefix(url.path + "/"),
                  let attributes = try? FileManager.default.attributesOfItem(atPath:file.path),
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
    private var closing: (index:Int, instance:AppInstance, deadline:TimeInterval, generation:UUID)?
    private var previousApps: AppState?

    private func identify(_ app: NSRunningApplication, _ index: Int) -> AppInstance? {
        guard identities.indices.contains(index), !app.isTerminated, app.processIdentifier > 0,
              app.bundleURL?.resolvingSymlinksInPath() == urls[index],
              app.bundleIdentifier == identities[index].bundle,
              app.executableURL?.resolvingSymlinksInPath() == identities[index].executable,
              let launched = app.launchDate else { return nil }
        return AppInstance(pid:app.processIdentifier,launched:launched)
    }
    private func runningApps() -> [Int:AppInstance] {
        let processes = NSWorkspace.shared.runningApplications
        var running = [Int:AppInstance]()
        for i in urls.indices {
            // The workspace list can lag a launch callback. Check the exact process first.
            if let owned = apps.owned[i], let live = NSRunningApplication(processIdentifier:owned.pid),
               identify(live,i) == owned {
                running[i] = owned
                continue
            }
            for process in processes where process.bundleIdentifier == identities[i].bundle {
                guard let instance = identify(process,i) else { continue }
                running[i] = instance
                break
            }
        }
        return running
    }
    private func queueAppFrame(_ data: Data) {
        guard let nonce = apps.nonce, self.nonce == nonce, let pipe else { return }
        let line = Data("\(nonce) 16 \(data.base64EncodedString())\n".utf8)
        writeQueue.async { try? pipe.write(contentsOf:line) }
    }
    private func reportApps(_ result: String = "state", _ index: Int = -1) {
        guard apps.nonce != nil else { return }
        // LaunchServices can publish a process before it invokes the completion
        // handler. Wait for attribution before publishing a periodic update.
        if result == "state", opening != nil, previousApps != nil { return }
        let running = runningApps()
        var snapshot = apps.snapshot(running,result:result,index:index)
        if result == "state", let pending = closing {
            if running[pending.index] != pending.instance {
                closing = nil
                if pending.generation == apps.generation {
                    snapshot = apps.snapshot(running,result:"closed",index:pending.index)
                }
            } else if ProcessInfo.processInfo.systemUptime >= pending.deadline {
                closing = nil
                if pending.generation == apps.generation {
                    snapshot = apps.snapshot(running,result:"failed",index:pending.index)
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
        // Keep in-flight operations busy across renewals. Their generation check
        // prevents late results from granting ownership or answering a new client.
        previousApps = nil
        let alert = appAlert
        appAlert = nil
        if let alert { activeWindow.endSheet(alert.window,returnCode:.cancel) }
    }
    private func requestApp(_ byte: Int) {
        guard libraryAllowed, apps.nonce == nonce, nonce != nil else { return }
        let running = runningApps()
        guard let request = apps.request(byte,count:urls.count,running:running) else { return }
        let i = request.index
        guard appAlert == nil, activeWindow.attachedSheet == nil, opening == nil, closing == nil else {
            reportApps("busy",i); return
        }
        guard apps.available(request,running:running),
              AppIdentity(urls[i]) == identities[i] else { reportApps("unavailable",i); return }
        let verb = request.close ? "Fechar" : (request.instance == nil ? "Abrir" : "Retomar")
        let alert = NSAlert()
        alert.messageText = verb + " " + urls[i].lastPathComponent + "?"
        alert.informativeText = urls[i].path + "\nO controle continua restrito ao aplicativo originalmente selecionado."
        alert.addButton(withTitle:"Recusar"); alert.addButton(withTitle:verb)
        let deadline = DispatchTime.now() + 30
        alert.informativeText += "\nO pedido expira em 30 segundos."
        appAlert = alert
        DispatchQueue.main.asyncAfter(deadline:deadline) { [weak self, weak alert] in
            guard let self, let alert, self.appAlert === alert else { return }
            self.activeWindow.endSheet(alert.window,returnCode:.cancel)
        }
        alert.beginSheetModal(for:activeWindow) { [weak self, weak alert] response in
            guard let self, let alert, self.appAlert === alert else { return }
            self.appAlert = nil
            self.performApp(request,confirmed:response == .alertSecondButtonReturn && DispatchTime.now() < deadline)
        }
    }
    private func performApp(_ request: AppLibrary.Request, confirmed: Bool) {
        let i = request.index
        guard apps.generation == request.generation, nonce == request.nonce, apps.nonce == nonce,
              process?.isRunning == true, libraryAllowed, opening == nil, closing == nil else { return }
        guard confirmed else { reportApps("denied",i); return }
        guard apps.permits(request,confirmed:confirmed,running:runningApps()),
              AppIdentity(urls[i]) == identities[i] else { reportApps("unavailable",i); return }
        if let expected = request.instance {
            guard let target = NSRunningApplication(processIdentifier:expected.pid),
                  identify(target,i) == expected else { reportApps("unavailable",i); return }
            if request.close {
                guard target.terminate() else { reportApps("failed",i); return }
                closing = (i,expected,ProcessInfo.processInfo.systemUptime+30,request.generation)
                reportApps("closing",i)
            } else {
                reportApps(target.activate(options:[]) ? "resumed" : "failed",i)
            }
            return
        }
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        configuration.promptsUserIfNeeded = false
        let ticket = UUID(), start = Date()
        opening = ticket
        DispatchQueue.main.asyncAfter(deadline:.now()+30) { [weak self] in
            guard let self, self.opening == ticket else { return }
            self.opening = nil
            if self.apps.generation == request.generation { self.reportApps("failed",i) }
        }
        NSWorkspace.shared.openApplication(at:urls[i],configuration:configuration) { [weak self] app, error in
            DispatchQueue.main.async {
                guard let self, self.opening == ticket else { return }
                self.opening = nil
                guard self.apps.generation == request.generation, self.apps.nonce == request.nonce,
                      self.nonce == request.nonce, self.process?.isRunning == true, self.libraryAllowed else { return }
                guard error == nil, let app, let instance = self.identify(app,i),
                      AppIdentity(self.urls[i]) == self.identities[i],
                      self.apps.recordLaunch(instance,at:i,started:start) else {
                    self.reportApps("failed",i)
                    return
                }
                self.reportApps("opened",i)
            }
        }
    }
    private var libraryAllowed: Bool { application != nil && isolate.state == .off && !urls.isEmpty }
    private func showFrame(_ data: Data) {
        guard data.count == 57600, let provider = CGDataProvider(data:data as CFData),
              let image = CGImage(width:160,height:90,bitsPerComponent:8,bitsPerPixel:32,bytesPerRow:640,
                                  space:CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo:[.byteOrder32Little,CGBitmapInfo(rawValue:CGImageAlphaInfo.noneSkipFirst.rawValue)],
                                  provider:provider,decode:nil,shouldInterpolate:true,intent:.defaultIntent) else { return }
        preview.image = NSImage(cgImage:image,size:NSSize(width:160,height:90))
        expiration?.invalidate()
        expiration = Timer.scheduledTimer(withTimeInterval:1.5,repeats:false) { [weak self] _ in self?.preview.image = nil }
    }
    // Each negotiation gets a fresh identity, even if a nonce is reused.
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
            // fileDescriptor raises an Objective-C exception on a closed handle.
            // A zero-byte write checks the handle without emitting a command.
            do { try pipe.write(contentsOf:Data()); return true }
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
            do { try channel.pipe.write(contentsOf:line) }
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
        let field = NSTextField(frame: NSMakeRect(0,0,300,28))
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle:"Enviar"); alert.addButton(withTitle:"Cancelar")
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
            NSPasteboard.general.setString(value, forType:.string)
        }
    }
    private func confirmCopy(_ incoming: String) -> Bool {
        let alert = NSAlert()
        alert.messageText = "Substituir o texto copiado no Mac?"
        let scroll = NSScrollView(frame: NSMakeRect(0,0,320,125))
        let preview = NSTextView(frame: scroll.bounds)
        preview.isEditable = false; preview.string = incoming
        scroll.documentView = preview; scroll.hasVerticalScroller = true
        alert.accessoryView = scroll
        alert.addButton(withTitle:"Copiar"); alert.addButton(withTitle:"Descartar")
        return alert.runModal() == .alertFirstButtonReturn
    }
    private func clear() {
        textChannel?.revoke()
        textChannel = nil
        endAppSession()
        nonce = nil; incoming = nil; expiration?.invalidate(); preview.image = nil
        send.isHidden = true; receive.isHidden = true
        requestDeadline = nil
        allowControl.state = .off
        allowControl.isHidden = true
        caption.isHidden = false
        code.stringValue = ""
        approve.isHidden = true; deny.isHidden = true
        refreshHostChrome()
    }
    @objc private func updateOptions() {
        let idle = process == nil
        roomButton.isEnabled = idle && rosterReady
        access.isEnabled = idle
        configure.isEnabled = idle && fixed
        if guest { target.selectItem(at:0); text.state = .off }
        text.isEnabled = idle && !guest
        target.isEnabled = idle && !guest
        let selected = target.selectedItem?.representedObject != nil
        if !selected { isolate.state = .off }
        isolate.isEnabled = idle && selected
        returnAudio.isEnabled = idle && selected && returnAudio.numberOfItems > 1
        if !selected { returnAudio.selectItem(at:0) }
        if returnAudio.indexOfSelectedItem > 0 { sound.state = .off }
        camera.isEnabled = idle && selected
        library.isEnabled = idle && selected && isolate.state == .off
        if !selected { camera.state = .off }
        if isolate.state == .on { sound.state = .off }
        sound.isEnabled = idle && isolate.state == .off && returnAudio.indexOfSelectedItem <= 0
        display.isEnabled = idle; quality.isEnabled = idle; codec.isEnabled = idle
        enroll.isEnabled = idle && !guest && devices.numberOfItems > 0 && devices.numberOfItems < 8 && revoke.isEnabled
        if !enroll.isEnabled { enroll.state = .off }
        refreshHostChrome()
    }
    func embed(in container: NSView, ownerWindow: NSWindow) {
        embeddedWindow = ownerWindow
        guard let source = window.contentView else { return }
        let width = container.bounds.width
        let canvas = HostSurface(frame: container.bounds, fill: HostTheme.canvas)
        let topExt = HostSurface(frame: NSMakeRect(0, 588, width, 58), fill: HostTheme.card)
        let topLineExt = HostSurface(frame: NSMakeRect(0, 588, width, 1), fill: HostTheme.line)
        let footerExt = HostSurface(frame: NSMakeRect(0, 0, width, 56), fill: HostTheme.card)
        let footerLineExt = HostSurface(frame: NSMakeRect(0, 55, width, 1), fill: HostTheme.line)
        for bg in [canvas, topExt, topLineExt, footerExt, footerLineExt] { container.addSubview(bg) }
        let wrapper = NSView(frame: NSMakeRect(floor((width - 510) / 2), 0, 510, 646))
        for view in source.subviews {
            view.removeFromSuperview()
            wrapper.addSubview(view)
        }
        container.addSubview(wrapper)
    }
    func prepare() {
        if process == nil {
            address.removeAllItems()
            var v6 = Set<String>()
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
                    if host.isV6 { v6.insert(host.host) }
                    else if address.item(withTitle: host.host) == nil { address.addItem(withTitle: host.host) }
                }
            }
            address.addItems(withTitles:v6.sorted())
            address.addItems(withTitles:["127.0.0.1","::1"])
            display.removeAllItems()
            for (n, screen) in NSScreen.screens.enumerated() {
                guard let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { continue }
                display.addItem(withTitle: "Tela " + String(n + 1) + " · " + screen.localizedName)
                display.lastItem?.representedObject = number
            }
            returnAudio.removeAllItems()
            returnAudio.addItem(withTitle:"Voz do aparelho · desligada")
            returnAudio.target = self; returnAudio.action = #selector(updateOptions)
            let outputs = Process(), buffer = Pipe()
            outputs.executableURL = executable; outputs.arguments = ["audio-outputs"]; outputs.standardOutput = buffer
            DispatchQueue.global().async {
                guard (try? outputs.run()) != nil else { return }
                let data = buffer.fileHandleForReading.readDataToEndOfFile()
                outputs.waitUntilExit()
                guard let names = try? JSONDecoder().decode([String].self,from:data) else { return }
                DispatchQueue.main.async {
                    if self.process != nil { return }
                    for name in names {
                        self.returnAudio.addItem(withTitle:"Voz do aparelho → " + name)
                        self.returnAudio.lastItem?.representedObject = name
                    }
                    self.updateOptions()
                }
            }
            target.removeAllItems()
            target.addItem(withTitle: "Somente visualizar")
            for app in NSWorkspace.shared.runningApplications where app.activationPolicy == .regular && app != NSRunningApplication.current {
                target.addItem(withTitle: "Controlar " + (app.localizedName ?? "aplicativo") + " (\(app.processIdentifier))")
                target.lastItem?.representedObject = app
            }
            state.stringValue = "Compartilhamento desligado. O vínculo fica salvo até ser revogado."
            refresh()
        }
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
    private func stillSelected(_ row: [String:String], _ version: UUID) -> Bool {
        rosterReady && refreshID == version && devices.selectedItem?.representedObject as? [String:String] == row
    }
    private func refresh() {
        let version = UUID()
        refreshID = version
        rosterReady = false
        devices.isEnabled = false
        revoke.isEnabled = false; rename.isEnabled = false
        updateOptions()
        let p = Process(), output = Pipe()
        p.executableURL = executable; p.arguments = ["permissions"]; p.standardOutput = output
        DispatchQueue.global().async {
            let rows: [[String:String]]? = {
                guard (try? p.run()) != nil else { return nil }
                let data = output.fileHandleForReading.readDataToEndOfFile()
                p.waitUntilExit()
                guard p.terminationStatus == 0 else { return nil }
                return try? JSONDecoder().decode([[String:String]].self,from:data)
            }()
            DispatchQueue.main.async { self.applyRoster(rows,version:version) }
        }
    }
    private func applyRoster(_ rows: [[String:String]]?, version: UUID) {
        guard refreshID == version else { return }
        let old = (devices.selectedItem?.representedObject as? [String:String])?["id"]
        devices.removeAllItems()
        rosterReady = rows != nil
        var ids = Set<String>()
        for row in rows ?? [] {
            guard let id = row["id"], id == "mac-screen" || id.hasPrefix("mac-screen-") else { continue }
            guard id == "mac-screen" || id.range(of:"^mac-screen-[a-fA-F0-9]{16}$",options:.regularExpression) != nil,
                  let revision = row["revision"], revision.count == 64, revision.allSatisfy({ $0.isHexDigit }),
                  let profile = row["profile"], ["Desktop","View","Mouse"].contains(profile),
                  ids.insert(id).inserted else { rosterReady = false; break }
            let identifier = id == "mac-screen" ? "Principal" : String(id.suffix(6)).uppercased()
            let name = UserDefaults.standard.string(forKey:aliasKey(row)).map { $0 + " · " + identifier } ?? identifier
            let role = profile == "Desktop" ? "controle" : (profile == "Mouse" ? "mouse" : "visualizar")
            let title = role + " · " + name
            let label = devices.itemTitles.contains(title) ? title + " · " + id : title
            let item = NSMenuItem(title:label,action:nil,keyEquivalent:"")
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
        if !available { devices.addItem(withTitle:rosterReady ? "Sem registros" : "Registros indisponíveis") }
        devices.toolTip = rosterReady ? nil : "Confira as Chaves e reabra o painel para tentar novamente."
        updateOptions()
    }
    @objc private func remove() {
        guard rosterReady, let row = devices.selectedItem?.representedObject as? [String:String],
              let id = row["id"], let revision = row["revision"] else { return }
        let version = refreshID
        let alert = NSAlert()
        alert.messageText = "Parar e revogar " + (devices.titleOfSelectedItem ?? "") + "?"
        alert.informativeText = "O compartilhamento será interrompido. Apenas o registro \(id) será removido. Para alterar o acesso, registre o aparelho novamente."
        alert.addButton(withTitle: "Cancelar"); alert.addButton(withTitle: "Revogar")
        guard alert.runModal() == .alertSecondButtonReturn else { return }
        guard stillSelected(row,version) else {
            state.stringValue = "A lista mudou. Confira o aparelho e confirme a revogação novamente."
            return
        }
        stop()
        let p = Process()
        p.executableURL = executable; p.arguments = ["revoke-peer",id,revision]
        do {
            try p.run(); p.waitUntilExit()
            if p.terminationStatus == 0 { UserDefaults.standard.removeObject(forKey:aliasKey(row)) }
            state.stringValue = p.terminationStatus == 0 ? "Acesso revogado." : "Não foi possível revogar. Confira as Chaves."
        } catch { state.stringValue = error.localizedDescription }
        refresh()
    }
    func windowWillClose(_ notification: Notification) { stop() }
    func stop() {
        resetAdjustment()
        permissionTimer?.invalidate()
        permissionTimer = nil
        room?.dismiss(); room = nil
        service?.stop(); service = nil
        clear()
        SharingService.stop(process,commands:pipe)
        pipe = nil
        process = nil; temporary = ""
        camera.state = .off; returnAudio.selectItem(at:0); text.state = .off; sound.state = .off
        opening = nil; closing = nil; apps = AppLibrary(); identities.removeAll()
        urls.removeAll(); library.title = "Escolher apps…"
        text.isEnabled = true; address.isEnabled = true; sound.isEnabled = true; target.isEnabled = true
        updateOptions()
        start.title = "Compartilhar"
        state.stringValue = "Compartilhamento desligado."
    }
    @objc private func answer(_ sender: NSButton) {
        guard let deadline = requestDeadline, !code.stringValue.isEmpty, let pipe else { return }
        let expired = DispatchTime.now() >= deadline
        let wantsControl = !allowControl.isHidden && allowControl.state == .on
        let unavailable = wantsControl && application?.isTerminated != false
        let decision = sender !== approve || expired || unavailable ? "deny" : (wantsControl ? "desktop" : "view")
        let line = Data("\(decision) \(code.stringValue)\n".utf8)
        clear()
        do { try pipe.write(contentsOf:line) }
        catch { state.stringValue = "Falha ao responder ao pedido. Tente registrar novamente."; return }
        if expired { state.stringValue = "O pedido expirou. Peça uma nova conexão." }
        else if unavailable { state.stringValue = "Aplicativo encerrado. Pedido recusado." }
        else if decision == "deny" { state.stringValue = "Pedido recusado." }
        else { state.stringValue = "Aguardando confirmação do aparelho…" }
    }
    @objc private func toggle() {
        if process != nil { stop(); return }
        guard let ip = address.titleOfSelectedItem else { return }
        let p = Process(), input = Pipe(), output = Pipe()
        guard let monitor = display.selectedItem?.representedObject as? NSNumber else { state.stringValue = "Tela indisponível."; return }
        var e = env
        let password = fixed ? savedPassword() : nil
        if fixed && password == nil { state.stringValue = "Defina uma senha nas Chaves primeiro."; return }
        if guest { e["STREAM_GUEST"] = fixed ? "fixed" : "temporary" }
        if codec.indexOfSelectedItem > 0 { e["STREAM_ENCODER"] = "hevc_videotoolbox" }
        if codec.indexOfSelectedItem == 2 { e["STREAM_10BIT"] = "1" }
        e["STREAM_MAC_DISPLAY"] = monitor.stringValue
        if enroll.state == .on { e["STREAM_ENROLL"] = "1" }
        let profile = Self.profiles[quality.indexOfSelectedItem]
        if quality.indexOfSelectedItem == 0 { e["STREAM_ADAPT"] = "1"; e["STREAM_PANEL"] = "1" }
        e["STREAM_FPS"] = String(profile.fps)
        e["STREAM_KBPS"] = String(profile.kbps)
        if profile.height > 0 { e["STREAM_MAX_HEIGHT"] = String(profile.height) }
        e["STREAM_CLIPBOARD"] = text.state == .on ? "1" : "0"
        e["STREAM_LOOPBACK"] = sound.state == .on ? "1" : "0"
        e["STREAM_RELIABLE"] = "1"; e["STREAM_UI_VIEW"] = "1"
        application = target.selectedItem?.representedObject as? NSRunningApplication
        if let app = application {
            guard !app.isTerminated else { state.stringValue = "Aplicativo encerrado. Reabra este painel."; return }
            if isolate.state == .on { e["STREAM_MAC_APP"] = String(app.processIdentifier) }
            e["STREAM_GAME_PID"] = String(app.processIdentifier); e["STREAM_INPUT"] = "1"
        }
        if application != nil, let endpoint = returnAudio.selectedItem?.representedObject as? String {
            e["STREAM_MIC_RETURN"] = endpoint
        }
        if libraryAllowed { e["STREAM_LIBRARY"] = "1" }
        if application != nil && camera.state == .on { e["STREAM_PREVIEW"] = "1" }
        guard let host = StreamAddress(ip) else { state.stringValue = "Endereço inválido."; return }
        p.environment = e; p.arguments = ["available",host.endpoint]
        p.executableURL = executable; p.standardInput = input; p.standardOutput = output
        do { try p.run() } catch { state.stringValue = error.localizedDescription; return }
        pipe = input.fileHandleForWriting; process = p
        permissionWatch = PermissionWatch(control: application != nil)
        checkPermissions()
        let timer = Timer(timeInterval:0.5,repeats:true) { [weak self, weak p] _ in
            guard let self, let p, self.process === p else { return }
            self.checkPermissions()
        }
        permissionTimer = timer
        RunLoop.main.add(timer,forMode:.common)
        if let password { try? pipe?.write(contentsOf:Data((password+"\n").utf8)) }
        else if guest { rotate() }
        text.isEnabled = false; address.isEnabled = false; target.isEnabled = false; sound.isEnabled = false
        updateOptions()
        start.title = "Parar"; state.stringValue = "Iniciando…"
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
                    self.state.stringValue = "Falha ao compartilhar. Confira as portas 4343 e 4344, a rede e as Chaves."
                }
            }
        }
    }
    private func event(_ line: String) {
        if service == nil, ["available","view","desktop","guest"].contains(line),
           let ip = address.titleOfSelectedItem, let host = StreamAddress(ip), !host.isLoopback {
            let announcement = NetService(domain: "local.", type: "_stream-lan._udp.", name: "", port: 4343)
            announcement.setTXTRecord(NetService.data(fromTXTRecord: [(host.isV6 ? "ipv6" : "ipv4"):Data(ip.utf8)]))
            announcement.publish()
            service = announcement
        }
        if line == "quality" || line.hasPrefix("quality ") {
            showAdjustment(line)
            return
        }
        if line == "guest-active" || line.hasPrefix("viewing ") ||
           line.hasPrefix("streaming-desktop ") || line.hasPrefix("streaming ") {
            resetAdjustment(active:true)
        } else if ["guest","guest-denied","expired","available","desktop","view","trusted","capture-failed"].contains(line)
                    || line.hasPrefix("request ") {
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
        let parts = line.split(separator: " ")
        if parts.count == 3, parts[0] == "extras", let mask = Int(parts[1]) {
            clear()
            guard (0...31).contains(mask), UInt64(parts[2]) != nil else { return }
            nonce = String(parts[2])
            if mask & 1 != 0, text.state == .on, let nonce, let process, let pipe {
                textChannel = TextChannel(nonce,process,pipe)
                send.isHidden = destination == nil
            }
            if mask & 16 != 0, libraryAllowed, let data = try? JSONEncoder().encode(urls.map({ $0.lastPathComponent })) {
                apps.nonce = nonce
                queueAppFrame(data)
                reportApps()
                appTimer = Timer.scheduledTimer(withTimeInterval:1,repeats:true) { [weak self] _ in self?.reportApps() }
            }
            return
        }
        if parts.count == 3, parts[0] == "extra", nonce != nil, parts[1] != "1" {
            guard let data = Data(base64Encoded:String(parts[2])) else { return }
            if parts[1] == "2", camera.state == .on { showFrame(data) }
            if parts[1] == "16", data.count == 1 { requestApp(Int(data[0])) }
            return
        }
        if parts.count >= 2, parts[0] == "extra", parts[1] == "1" {
            guard parts.count == 3, destination != nil, parts[2].utf8.count <= 21848,
                  let bytes = Data(base64Encoded:String(parts[2])), Self.validText(bytes),
                  let value = String(data:bytes,encoding:.utf8) else { return }
            incoming = value; receive.isHidden = false
            return
        }
        clear()
        if parts.count == 3, parts[0] == "request" {
            guard parts[2].utf8.count == 6, parts[2].utf8.allSatisfy({ (48...57).contains($0) }) else { return }
            code.stringValue = String(parts[2])
            let canControl = application?.isTerminated == false
            caption.isHidden = canControl
            allowControl.isHidden = !canControl
            state.stringValue = "Pedido de \(parts[1]). Confira o código no outro aparelho. " +
                (canControl ? "Por padrão, só visualização. A escolha vale para sessões futuras." : "O vínculo permite apenas visualizar.")
            approve.isHidden = false; deny.isHidden = false
            refreshHostChrome()
            // The service has a 60-second approval timeout. Discard stale UI before it expires.
            let deadline = DispatchTime.now() + 50
            requestDeadline = deadline
            DispatchQueue.main.asyncAfter(deadline:deadline) { [weak self] in
                guard let self, self.requestDeadline == deadline else { return }
                self.answer(self.deny)
            }
        } else if line == "available" { state.stringValue = "Aguardando um pedido de registro na rede local." }
        else if line == "desktop" || line == "view" {
            // The service reports the aggregate grants, not the last device's role.
            state.stringValue = "Aguardando conexão. Confira o acesso de cada aparelho na lista de registros."
            refresh()
        } else if line.hasPrefix("viewing ") || line.hasPrefix("streaming-desktop ") {
            state.stringValue = "Sessão com \(parts.last ?? ""). Use Parar para interromper."
        } else if line == "capture-failed" {
            state.stringValue = "Falha na sessão. Abra Permissões para conferir a captura e o controle. Verifique também o FFmpeg."
        }
    }
}
