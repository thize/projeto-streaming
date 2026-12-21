import Cocoa
import VideoToolbox
import AVFoundation
import CoreImage

// Serialize pipe writes. A slow network drops video frames at the capture output.
final class Preview: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    let queue = DispatchQueue(label: "stream.preview")
    let capture = AVCaptureSession()
    let context = CIContext()
    let file: FileHandle
    let nonce: String
    var last = -Double.infinity
    var publish = false
    init(_ file: FileHandle, _ nonce: String) {
        self.file = file
        self.nonce = nonce
    }
    func send(_ kind: Int, _ data: Data) {
        try? file.write(contentsOf: Data("\(nonce) \(kind) \(data.base64EncodedString())\n".utf8))
    }
    func start() -> Bool {
        guard let device = AVCaptureDevice.default(for: .video),
              let input = try? AVCaptureDeviceInput(device: device), capture.canAddInput(input) else { return false }
        capture.addInput(input)
        if capture.canSetSessionPreset(.vga640x480) { capture.sessionPreset = .vga640x480 }
        let output = AVCaptureVideoDataOutput()
        output.alwaysDiscardsLateVideoFrames = true
        output.setSampleBufferDelegate(self, queue: queue)
        guard capture.canAddOutput(output) else { return false }
        capture.addOutput(output)
        capture.startRunning()
        return capture.isRunning
    }
    func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        let now = ProcessInfo.processInfo.systemUptime
        guard now - last >= (publish ? 0.060 : 0.33), let buffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        last = now
        let image = CIImage(cvPixelBuffer: buffer)
        if publish {
            let scale = max(640 / image.extent.width, 360 / image.extent.height)
            let resized = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
            let crop = resized.cropped(to: CGRect(x: floor(resized.extent.midX - 320), y: floor(resized.extent.midY - 180), width: 640, height: 360))
            let quality = CIImageRepresentationOption(rawValue: kCGImageDestinationLossyCompressionQuality as String)
            for level in [0.72, 0.45, 0.2] {
                if let jpeg = context.jpegRepresentation(of: crop, colorSpace: CGColorSpaceCreateDeviceRGB(), options: [quality: level]), jpeg.count <= 65535 {
                    send(8, jpeg)
                    break
                }
            }
            return
        }
        let scale = max(160 / image.extent.width, 90 / image.extent.height)
        let resized = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        var data = Data(count: 160 * 90 * 4)
        data.withUnsafeMutableBytes { bytes in
            context.render(resized, toBitmap: bytes.baseAddress!, rowBytes: 640,
                bounds: CGRect(x: floor(resized.extent.midX - 80), y: floor(resized.extent.midY - 45), width: 160, height: 90),
                format: .BGRA8, colorSpace: CGColorSpaceCreateDeviceRGB())
        }
        send(2, data)
    }
}


// Run before the UI, discovery and capture are initialized. LaunchServices
// can check the installed app's own permissions without requesting any.
if CommandLine.arguments.dropFirst().elementsEqual(["--check-permissions"]) {
    let flags = ["screenCapture": CGPreflightScreenCaptureAccess(),
                 "accessibility": AXIsProcessTrusted()]
    let json = try JSONEncoder().encode(flags)
    print(String(decoding: json, as: UTF8.self))
    exit(0)
}

// The peer process can exit during a camera frame write.
signal(SIGPIPE, SIG_IGN)
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let menu = NSMenu()
let main = NSMenu()
menu.addItem(withTitle: "Stream", action: nil, keyEquivalent: "").submenu = main
main.addItem(withTitle: "Sair do Stream", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
let edit = NSMenu(title: "Editar")
menu.addItem(withTitle: "Editar", action: nil, keyEquivalent: "").submenu = edit
for (title, action, key) in [
    ("Recortar", #selector(NSText.cut(_:)), "x"),
    ("Copiar", #selector(NSText.copy(_:)), "c"),
    ("Colar", #selector(NSText.paste(_:)), "v"),
    ("Selecionar tudo", #selector(NSText.selectAll(_:)), "a")
] {
    edit.addItem(withTitle: title, action: action, keyEquivalent: key)
}
app.mainMenu = menu

private enum ClientTheme {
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
}

private final class ClientSurface: NSView {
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

class Client: NSObject, NSApplicationDelegate, NSComboBoxDelegate {
    var nearbyEndpoint: String?
    private var peerCertificate: String?
    private(set) var retry: (endpoint: String, certificate: String, requireScreen: Bool)?
    var retryEndpoint: String? { retry?.endpoint }

    func nearbyArguments(_ endpoint: String) -> [String]? {
        guard let retry else { return ["connect", endpoint] }
        guard token.isHidden, manual.state == .off, guest.state == .off,
              retry.endpoint == endpoint else { return nil }
        if retry.requireScreen { options[4].state = .on }
        return ["reconnect", endpoint, retry.certificate]
    }

    func controlTextDidChange(_ notification: Notification) { destinationChanged() }
    func comboBoxSelectionDidChange(_ notification: Notification) { destinationChanged() }

    private func destinationChanged() {
        guard process == nil else { return }
        clearRetry()
        clearTemporaryAccess()
    }

    private let temporaryOptions = [1,2,3,7]
    private var grantEndpoint: String?
    private var grantGeneration = UUID()
    private var awaitingPermission = false
    private let resetAccess = NSButton(title:"Limpar acessos",target:nil,action:nil)

    private var selectedEndpoint: String? {
        StreamAddress(ip.stringValue.trimmingCharacters(in:.whitespacesAndNewlines))?.endpoint
    }

    @objc func clearTemporaryAccess() {
        guard process == nil else { return }
        let changed = temporaryOptions.contains { options[$0].state == .on }
        discardGrants()
        if changed { show("Microfone, câmeras e texto desativados. Confira os acessos antes de conectar.") }
        refreshChrome()
    }

    private func discardGrants() {
        grantGeneration = UUID()
        grantEndpoint = nil
        for i in temporaryOptions { options[i].state = .off }
        refreshChrome()
    }

    // Also check at launch in case an address was assigned without a delegate event.
    func grantsMatchDestination() -> Bool {
        !temporaryOptions.contains { options[$0].state == .on } ||
            (grantEndpoint != nil && grantEndpoint == selectedEndpoint)
    }

    private func clearRetry() {
        guard retryEndpoint != nil else { return }
        retry = nil
        options[4].isEnabled = token.isHidden
        button.title = "Conectar"
        show("Confira o endereço antes de conectar.")
    }

    let window = NSWindow(contentRect: NSMakeRect(0, 0, 600, 700),
                          styleMask: [.titled, .closable, .miniaturizable],
                          backing: .buffered, defer: false)
    let hostPanel = HostPanel()
    let diagnostics = Diagnostics()
    var savedDevices = SavedDeviceStore()
    var discoveredHosts = [String]()
    @objc func share() { hostPanel.open() }
    let ip = NSComboBox(frame: NSMakeRect(38, 330, 396, 28))
    let heading = NSTextField(labelWithString: "Conectar ou parear")
    let hint = NSTextField(labelWithString: "Buscando na rede local…")
    let guest = NSButton(checkboxWithTitle: "Entrar com senha", target:nil, action:nil)
    let manual = NSButton(checkboxWithTitle: "Convite manual", target: nil, action: nil)
    var scanning = false
    let token = NSSecureTextField(frame: NSMakeRect(38, 244, 524, 26))
    let comparison = NSTextField(labelWithString: "")
    let status = NSTextField(wrappingLabelWithString: "")
    let button = NSButton(title: "Conectar", target: nil, action: nil)
    private let tabs = NSSegmentedControl(labels: ["Computadores", "Host", "Preferências"], trackingMode: .selectOne, target: nil, action: nil)
    private let computersView = NSView(frame: NSMakeRect(0, 56, 600, 590))
    private let hostView = NSView(frame: NSMakeRect(0, 0, 600, 646))
    private let preferencesView = NSView(frame: NSMakeRect(0, 56, 600, 590))
    private let clientFooter = NSView(frame: NSMakeRect(0, 0, 600, 56))
    private let savedCountLabel = NSTextField(labelWithString: "0 salvos")
    private let savedScroll = NSScrollView(frame: NSMakeRect(36, 454, 528, 86))
    private let savedListContainer = NSView(frame: NSMakeRect(0, 0, 512, 86))
    private let statusPill = NSTextField(labelWithString: "● Buscando…")
    private let scopeSummary = NSTextField(labelWithString: "")
    private let scanButton = NSButton(title: "Buscar na rede", target: nil, action: nil)
    private let prefsLink = NSButton(title: "Preferências →", target: nil, action: nil)
    private var statusCard: ClientSurface?
    private var uiBuilt = false
    var process: Process?
    var stage = ""
    var unsaved = false
    let options = [
        "Ouvir som do computador, se enviado",
        "Enviar microfone • Ctrl+Alt+Shift+F8 no controle completo",
        "Sincronizar texto novo nos dois sentidos • até 16 KiB",
        "Enviar webcam para prévia no launcher • 160 × 90",
        "Exigir tela selecionada no PC • física ou virtual já ativa",
        "Enviar controles de jogo como Xbox • até 4",
        "Vibração em controles compatíveis",
        "Webcam em apps do PC via OBS • 640 × 360"
    ].map { NSButton(checkboxWithTitle: $0, target: nil, action: nil) }
    let overlayOption = NSButton(checkboxWithTitle: "Overlay de estatísticas", target: nil, action: nil)
    let detail = NSTextField(wrappingLabelWithString: "")
    var preview: Preview?
    var pipe: FileHandle?
    var previous = 0
    var syncText = false
    var notes = [String]()
    func note(_ text: String) {
        notes.append(text)
        detail.stringValue = notes.joined(separator: " • ")
    }
    @objc func authorize(_ sender: NSButton) {
        requestGrant(sender) { kind, complete in
            AVCaptureDevice.requestAccess(for:kind) { allowed in
                DispatchQueue.main.async {
                    complete(allowed && AVCaptureDevice.default(for:kind) != nil)
                }
            }
        }
    }
    func requestGrant(_ sender: NSButton, request: (AVMediaType, @escaping (Bool) -> Void) -> Void) {
        guard process == nil, sender.state == .on else { return }
        guard let endpoint = selectedEndpoint, guest.state == .off,
              token.isHidden || sender === options[1] else {
            discardGrants()
            show("Escolha o computador antes de autorizar o acesso.", error:true)
            return
        }
        if let grantEndpoint, grantEndpoint != endpoint {
            discardGrants()
            sender.state = .on
        }
        grantEndpoint = endpoint
        if sender === options[2] { return }
        let generation = grantGeneration
        awaitingPermission = true
        let kind: AVMediaType = sender === options[1] ? .audio : .video
        options[1].isEnabled = false
        if sender === options[7] { options[3].state = .off }
        if sender === options[3] { options[7].state = .off }
        options[7].isEnabled = false
        options[3].isEnabled = false
        guest.isEnabled = false
        manual.isEnabled = false
        button.isEnabled = false
        request(kind) { allowed in
            self.awaitingPermission = false
            self.button.isEnabled = true
            self.options[1].isEnabled = self.guest.state == .off
            self.options[3].isEnabled = self.token.isHidden
            self.options[7].isEnabled = self.token.isHidden
            self.guest.isEnabled = true
            self.manual.isEnabled = true
            guard generation == self.grantGeneration else { return }
            guard endpoint == self.selectedEndpoint else { self.clearTemporaryAccess(); return }
            if !allowed {
                sender.state = .off
                self.show("Dispositivo ausente ou acesso negado. Confira Privacidade e Segurança.", error: true)
            }
            self.refreshChrome()
        }
        refreshChrome()
    }
    func stopExtras() {
        syncText = false
        if let link = preview { link.queue.async { link.capture.stopRunning() } }
        preview = nil
        pipe = nil
    }
    func pollText() {
        guard syncText, let link = preview, previous != NSPasteboard.general.changeCount else { return }
        let board = NSPasteboard.general
        previous = board.changeCount
        guard let text = board.string(forType: .string), (1...16384).contains(text.utf8.count) else { return }
        link.queue.async { link.send(1, Data(text.utf8)) }
    }
    func devices(_ event: String) -> Bool {
        let parts = event.split(separator: " ")
        if event == "sound-received" { note("Áudio recebido"); return true }
        if event == "mic-on" { note("Microfone autorizado"); return true }
        if event == "mic-denied" { note("Microfone recusado"); return true }
        if parts.count == 2, parts[0] == "accepted", let mask = Int(parts[1]) {
            if options[2].state == .on && mask & 1 == 0 { note("Texto recusado") }
            if options[3].state == .on && mask & 2 == 0 { note("Webcam recusada") }
            if options[7].state == .on && mask & 8 == 0 { note("Câmera para apps recusada") }
            if mask & 4 != 0 { note("Tela selecionada") }
            return true
        }
        if parts.count == 3, parts[0] == "extras", let mask = Int(parts[1]), let file = pipe {
            let link = Preview(file, String(parts[2]))
            preview = link
            if mask & 1 != 0 && options[2].state == .on {
                previous = NSPasteboard.general.changeCount
                syncText = true
                note("Texto ativo")
            }
            link.publish = mask & 8 != 0 && options[7].state == .on
            if link.publish || (mask & 2 != 0 && options[3].state == .on) {
                link.queue.async {
                    let ok = link.start()
                    DispatchQueue.main.async {
                        if self.preview === link { self.note(ok ? "Webcam iniciada" : "Webcam indisponível") }
                    }
                }
            }
            return true
        }
        if parts.count == 3, parts[0] == "extra", parts[1] == "1", syncText,
           let data = Data(base64Encoded: String(parts[2])), let text = String(data: data, encoding: .utf8) {
            let board = NSPasteboard.general
            board.clearContents()
            board.setString(text, forType: .string)
            previous = board.changeCount
            return true
        }
        return false
    }


    private var hostPrepared = false
    @objc private func switchTab() {
        let seg = tabs.selectedSegment
        computersView.isHidden = seg != 0
        hostView.isHidden = seg != 1
        preferencesView.isHidden = seg != 2
        clientFooter.isHidden = seg == 1
        if seg == 1 && !hostPrepared {
            hostPrepared = true
            hostPanel.prepare()
        }
    }

    @objc private func openPreferences() {
        tabs.selectedSegment = 2
        switchTab()
    }

    @objc private func optionChanged() {
        UserDefaults.standard.set(overlayOption.state == .on, forKey: "streamOverlay")
        refreshChrome()
    }

    @objc private func scanNow() {
        scan()
    }

    private func syncComboBox() {
        let merged = savedDevices.mergedAddresses(nearby: discoveredHosts)
        if ip.objectValues as? [String] != merged {
            let current = ip.stringValue
            ip.delegate = nil
            defer { ip.delegate = self }
            ip.removeAllItems()
            ip.addItems(withObjectValues: merged)
            ip.stringValue = current.isEmpty ? (merged.first ?? "") : current
        }
    }

    private func rebuildSavedList() {
        guard uiBuilt else { return }
        let items = savedDevices.devices
        savedCountLabel.stringValue = items.count == 1 ? "1 salvo" : "\(items.count) salvos"
        for sub in savedListContainer.subviews { sub.removeFromSuperview() }
        let width: CGFloat = 512
        if items.isEmpty {
            savedListContainer.frame = NSMakeRect(0, 0, width, 82)
            let empty = NSTextField(wrappingLabelWithString: "Conecte-se a um computador uma vez para salvá-lo aqui permanentemente (inclusive via Tailscale ou IP manual).")
            empty.frame = NSMakeRect(4, 24, width - 8, 36)
            empty.font = .systemFont(ofSize: 11.5)
            empty.textColor = ClientTheme.dim
            savedListContainer.addSubview(empty)
            return
        }
        let onlineEndpoints = Set(discoveredHosts.compactMap { StreamAddress($0)?.endpoint })
        let rowHeight: CGFloat = 34
        let totalHeight = max(86, CGFloat(items.count) * rowHeight)
        savedListContainer.frame = NSMakeRect(0, 0, width, totalHeight)
        let busy = process != nil
        for (idx, dev) in items.enumerated() {
            let y = totalHeight - CGFloat(idx + 1) * rowHeight + 2
            let row = ClientSurface(frame: NSMakeRect(0, y, width, 30), fill: ClientTheme.soft, border: ClientTheme.line, radius: 6)

            let online = onlineEndpoints.contains(dev.endpoint)
            let dot = NSTextField(labelWithString: "●")
            dot.frame = NSMakeRect(8, 6, 14, 18)
            dot.font = .systemFont(ofSize: 10)
            dot.textColor = online ? ClientTheme.ok : ClientTheme.dim
            dot.toolTip = online ? "Online na rede local" : "Dispositivo salvo"
            row.addSubview(dot)

            let star = NSButton(title: dev.favorite ? "★" : "☆", target: self, action: #selector(toggleSavedFavorite(_:)))
            star.tag = idx
            star.isBordered = false
            star.frame = NSMakeRect(22, 4, 22, 22)
            star.font = .systemFont(ofSize: 13)
            star.contentTintColor = dev.favorite ? .systemOrange : ClientTheme.dim
            star.toolTip = dev.favorite ? "Remover dos favoritos" : "Fixar como favorito"
            star.isEnabled = !busy
            row.addSubview(star)

            let caption = dev.name.isEmpty
                ? dev.address + (online ? "  ·  Online" : "  ·  Salvo")
                : "\(dev.name)  ·  \(dev.address)"
            let label = NSTextField(labelWithString: caption)
            label.frame = NSMakeRect(46, 6, 258, 18)
            label.font = .systemFont(ofSize: 12, weight: .medium)
            label.textColor = ClientTheme.text
            label.lineBreakMode = .byTruncatingTail
            row.addSubview(label)

            let connectBtn = NSButton(title: "Conectar", target: self, action: #selector(connectSavedDevice(_:)))
            connectBtn.tag = idx
            connectBtn.frame = NSMakeRect(308, 3, 74, 24)
            connectBtn.bezelStyle = .rounded
            connectBtn.controlSize = .small
            connectBtn.isEnabled = !busy
            row.addSubview(connectBtn)

            let renameBtn = NSButton(title: "Nome", target: self, action: #selector(renameSavedDevice(_:)))
            renameBtn.tag = idx
            renameBtn.frame = NSMakeRect(384, 3, 56, 24)
            renameBtn.bezelStyle = .rounded
            renameBtn.controlSize = .small
            renameBtn.isEnabled = !busy
            row.addSubview(renameBtn)

            let forgetBtn = NSButton(title: "Esquecer", target: self, action: #selector(forgetSavedDevice(_:)))
            forgetBtn.tag = idx
            forgetBtn.frame = NSMakeRect(442, 3, 66, 24)
            forgetBtn.bezelStyle = .rounded
            forgetBtn.controlSize = .small
            forgetBtn.contentTintColor = ClientTheme.danger
            forgetBtn.isEnabled = !busy
            row.addSubview(forgetBtn)

            savedListContainer.addSubview(row)
        }
        savedListContainer.scroll(NSMakePoint(0, totalHeight))
    }

    @objc private func connectSavedDevice(_ sender: NSButton) {
        guard process == nil, sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
        let dev = savedDevices.devices[sender.tag]
        if ip.stringValue != dev.address {
            ip.stringValue = dev.address
            destinationChanged()
        }
        if guest.state == .on {
            guest.state = .off
            changeMode()
        }
        if dev.manualRecord != nil && dev.fingerprint == nil {
            if manual.state == .off {
                manual.state = .on
                selectManual()
            }
        } else if manual.state == .on {
            manual.state = .off
            selectManual()
        }
        connect()
    }

    @objc private func toggleSavedFavorite(_ sender: NSButton) {
        guard process == nil, sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
        savedDevices.toggleFavorite(endpoint: savedDevices.devices[sender.tag].endpoint)
        syncComboBox()
        rebuildSavedList()
    }

    @objc private func renameSavedDevice(_ sender: NSButton) {
        guard process == nil, sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
        let dev = savedDevices.devices[sender.tag]
        let alert = NSAlert()
        alert.messageText = "Nome do computador"
        alert.informativeText = "Defina um apelido para \(dev.address)."
        let field = NSTextField(frame: NSMakeRect(0, 0, 260, 24))
        field.stringValue = dev.name
        field.placeholderString = "Ex.: PC Gamer, Escritório"
        alert.accessoryView = field
        alert.addButton(withTitle: "Salvar")
        alert.addButton(withTitle: "Cancelar")
        if alert.runModal() == .alertFirstButtonReturn {
            savedDevices.rename(endpoint: dev.endpoint, name: field.stringValue)
            rebuildSavedList()
        }
    }

    func forgetDevice(endpoint: String, purgeKeychain: Bool = true) {
        guard let removed = savedDevices.forget(endpoint: endpoint) else { return }
        if retry?.endpoint == endpoint { clearRetry() }
        if purgeKeychain, let exe = Bundle.main.executableURL?.deletingLastPathComponent().appendingPathComponent("stream") {
            let ids = removed.vaultIds
            if !ids.isEmpty {
                DispatchQueue.global().async {
                    for id in ids {
                        let p = Process()
                        p.executableURL = exe
                        p.arguments = ["pair-delete", id]
                        try? p.run()
                        p.waitUntilExit()
                    }
                }
            }
        }
        syncComboBox()
        rebuildSavedList()
    }

    @objc private func forgetSavedDevice(_ sender: NSButton) {
        guard process == nil, sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
        let dev = savedDevices.devices[sender.tag]
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "Esquecer \(dev.title)?"
        alert.informativeText = "O dispositivo e o vínculo salvo neste Mac serão removidos. Você precisará parear novamente na próxima conexão."
        alert.addButton(withTitle: "Esquecer")
        alert.addButton(withTitle: "Cancelar")
        if alert.runModal() == .alertFirstButtonReturn {
            forgetDevice(endpoint: dev.endpoint)
            show("Dispositivo \(dev.title) removido.")
        }
    }

    private func refreshChrome() {
        guard uiBuilt else { return }
        let tempCount = temporaryOptions.filter { options[$0].state == .on }.count
        let hostLabel = hostPanel.hasPendingRequest ? "● Pedido" : (hostPanel.isSharing ? "● Host" : "Host")
        tabs.setLabel(hostLabel, forSegment: 1)
        tabs.setLabel(tempCount > 0 ? "Preferências (\(tempCount))" : "Preferências", forSegment: 2)

        if guest.state == .on {
            var line = options[0].state == .on
                ? "Somente visualização · som do PC (sem registro)"
                : "Somente visualização (sem som e sem registro)"
            if overlayOption.state == .on { line += " · Overlay" }
            scopeSummary.stringValue = line
        } else if manual.state == .on {
            var parts = ["Tela e mouse"]
            if options[0].state == .on { parts.append("Som") }
            if options[1].state == .on { parts.append("Microfone") }
            if overlayOption.state == .on { parts.append("Overlay") }
            scopeSummary.stringValue = "Convite manual · " + parts.joined(separator: " · ")
        } else {
            var parts = ["Tela e mouse"]
            if options[0].state == .on { parts.append("Som") }
            if options[5].state == .on { parts.append("Controles") }
            if overlayOption.state == .on { parts.append("Overlay") }
            var temps = [String]()
            if options[1].state == .on { temps.append("Mic") }
            if options[2].state == .on { temps.append("Texto") }
            if options[3].state == .on || options[7].state == .on { temps.append("Câmera") }
            if !temps.isEmpty { parts.append("Temporários: " + temps.joined(separator: ", ")) }
            scopeSummary.stringValue = parts.joined(separator: " · ")
        }

        if process != nil {
            if stage == "compare" {
                statusPill.stringValue = "● Aguardando código"
                statusPill.textColor = ClientTheme.blue
            } else if stage == "connected" {
                statusPill.stringValue = "● Em sessão"
                statusPill.textColor = ClientTheme.ok
            } else {
                statusPill.stringValue = "● Conectando…"
                statusPill.textColor = ClientTheme.blue
            }
        } else if scanning {
            statusPill.stringValue = "● Buscando…"
            statusPill.textColor = ClientTheme.dim
        } else if ip.numberOfItems > 0 {
            statusPill.stringValue = "● Disponível"
            statusPill.textColor = ClientTheme.ok
        } else {
            statusPill.stringValue = "● Pronto"
            statusPill.textColor = ClientTheme.dim
        }

        if process != nil && stage == "connected" {
            button.bezelColor = .systemRed
        } else {
            button.bezelColor = ClientTheme.blue
        }
        scanButton.isEnabled = process == nil && !scanning
        resetAccess.isEnabled = process == nil && tempCount > 0

        let pairing = !comparison.isHidden
        statusCard?.fill = pairing ? ClientTheme.accentSoft : ClientTheme.soft
        statusCard?.border = pairing ? ClientTheme.blue : ClientTheme.line
        status.frame = pairing ? NSMakeRect(204, 40, 356, 76) : NSMakeRect(38, 70, 524, 54)
        detail.isHidden = pairing
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        window.title = "Stream"
        window.isReleasedWhenClosed = false
        guard let root = window.contentView else { return }

        let canvas = ClientSurface(frame: root.bounds, fill: ClientTheme.canvas)
        root.addSubview(canvas)

        let topBar = ClientSurface(frame: NSMakeRect(0, 646, 600, 54), fill: ClientTheme.card)
        let topLine = ClientSurface(frame: NSMakeRect(0, 646, 600, 1), fill: ClientTheme.line)
        root.addSubview(topBar)
        root.addSubview(topLine)

        let brandIcon = NSImageView(frame: NSMakeRect(18, 663, 20, 20))
        brandIcon.image = NSImage(systemSymbolName: "desktopcomputer", accessibilityDescription: "Stream")
        brandIcon.contentTintColor = ClientTheme.blue
        root.addSubview(brandIcon)

        let brand = NSTextField(labelWithString: "Stream")
        brand.frame = NSMakeRect(44, 661, 64, 24)
        brand.font = .systemFont(ofSize: 16, weight: .semibold)
        brand.textColor = ClientTheme.text
        root.addSubview(brand)

        let subtitle = NSTextField(labelWithString: "Rede local")
        subtitle.frame = NSMakeRect(108, 664, 96, 18)
        subtitle.font = .systemFont(ofSize: 12)
        subtitle.textColor = ClientTheme.dim
        root.addSubview(subtitle)

        tabs.frame = NSMakeRect(226, 659, 356, 28)
        tabs.selectedSegment = 0
        tabs.target = self
        tabs.action = #selector(switchTab)
        root.addSubview(tabs)

        // Tab 0 · Computadores (layout unificado 600×700 com Meus dispositivos salvos)
        let savedCard = ClientSurface(frame: NSMakeRect(20, 444, 560, 132), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        computersView.addSubview(savedCard)

        let savedIcon = NSImageView(frame: NSMakeRect(38, 548, 18, 18))
        savedIcon.image = NSImage(systemSymbolName: "bookmark.fill", accessibilityDescription: nil)
        savedIcon.contentTintColor = ClientTheme.blue
        computersView.addSubview(savedIcon)

        let savedHeading = NSTextField(labelWithString: "Meus dispositivos salvos")
        savedHeading.frame = NSMakeRect(62, 546, 280, 22)
        savedHeading.font = .systemFont(ofSize: 14, weight: .semibold)
        savedHeading.textColor = ClientTheme.text
        computersView.addSubview(savedHeading)

        savedCountLabel.frame = NSMakeRect(398, 548, 164, 18)
        savedCountLabel.alignment = .right
        savedCountLabel.font = .systemFont(ofSize: 11.5, weight: .semibold)
        savedCountLabel.textColor = ClientTheme.dim
        computersView.addSubview(savedCountLabel)

        savedScroll.frame = NSMakeRect(36, 454, 528, 86)
        savedScroll.drawsBackground = false
        savedScroll.hasVerticalScroller = true
        savedScroll.autohidesScrollers = true
        savedScroll.borderType = .noBorder
        savedScroll.documentView = savedListContainer
        computersView.addSubview(savedScroll)

        let card1 = ClientSurface(frame: NSMakeRect(20, 232, 560, 200), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        computersView.addSubview(card1)

        let hostIcon = NSImageView(frame: NSMakeRect(38, 396, 22, 22))
        hostIcon.image = NSImage(systemSymbolName: "display", accessibilityDescription: nil)
        hostIcon.contentTintColor = ClientTheme.blue
        computersView.addSubview(hostIcon)

        heading.frame = NSMakeRect(68, 395, 280, 24)
        heading.font = .systemFont(ofSize: 16, weight: .semibold)
        heading.textColor = ClientTheme.text
        computersView.addSubview(heading)

        statusPill.frame = NSMakeRect(360, 397, 202, 20)
        statusPill.alignment = .right
        statusPill.font = .systemFont(ofSize: 12, weight: .semibold)
        statusPill.textColor = ClientTheme.ok
        computersView.addSubview(statusPill)

        computersView.addSubview(ClientSurface(frame: NSMakeRect(38, 386, 524, 1), fill: ClientTheme.line))

        let ipLabel = NSTextField(labelWithString: "Endereço do PC (rede local, Tailscale ou IP)")
        ipLabel.frame = NSMakeRect(38, 362, 360, 18)
        ipLabel.font = .systemFont(ofSize: 12)
        ipLabel.textColor = ClientTheme.dim
        computersView.addSubview(ipLabel)

        ip.frame = NSMakeRect(38, 330, 396, 28)
        ip.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        ip.delegate = self
        ip.placeholderString = "Escolha um PC ou digite o IP"
        ip.stringValue = UserDefaults.standard.string(forKey: "ip") ?? savedDevices.devices.first?.address ?? ""
        computersView.addSubview(ip)

        scanButton.frame = NSMakeRect(442, 329, 120, 30)
        scanButton.target = self
        scanButton.action = #selector(scanNow)
        computersView.addSubview(scanButton)

        hint.frame = NSMakeRect(38, 307, 524, 18)
        hint.textColor = ClientTheme.dim
        hint.font = .systemFont(ofSize: 12)
        computersView.addSubview(hint)

        manual.frame = NSMakeRect(38, 278, 168, 22)
        manual.target = self
        manual.action = #selector(selectManual)
        computersView.addSubview(manual)

        guest.frame = NSMakeRect(220, 278, 180, 22)
        guest.target = self
        guest.action = #selector(selectGuest)
        computersView.addSubview(guest)

        token.frame = NSMakeRect(38, 244, 524, 26)
        token.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        token.isHidden = true
        token.delegate = self
        token.placeholderString = "Código ou deixe em branco se já salvou"
        computersView.addSubview(token)

        let card2 = ClientSurface(frame: NSMakeRect(20, 152, 560, 68), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        computersView.addSubview(card2)

        let lockIcon = NSImageView(frame: NSMakeRect(38, 176, 20, 20))
        lockIcon.image = NSImage(systemSymbolName: "lock.shield", accessibilityDescription: nil)
        lockIcon.contentTintColor = ClientTheme.dim
        computersView.addSubview(lockIcon)

        let scopeTitle = NSTextField(labelWithString: "Recursos da sessão")
        scopeTitle.frame = NSMakeRect(66, 188, 340, 18)
        scopeTitle.font = .systemFont(ofSize: 13, weight: .semibold)
        scopeTitle.textColor = ClientTheme.text
        computersView.addSubview(scopeTitle)

        scopeSummary.frame = NSMakeRect(66, 166, 368, 18)
        scopeSummary.font = .systemFont(ofSize: 12)
        scopeSummary.textColor = ClientTheme.dim
        scopeSummary.lineBreakMode = .byTruncatingTail
        computersView.addSubview(scopeSummary)

        prefsLink.frame = NSMakeRect(446, 171, 116, 30)
        prefsLink.target = self
        prefsLink.action = #selector(openPreferences)
        computersView.addSubview(prefsLink)

        let sCard = ClientSurface(frame: NSMakeRect(20, 14, 560, 126), fill: ClientTheme.soft, border: ClientTheme.line, radius: 9)
        statusCard = sCard
        computersView.addSubview(sCard)

        comparison.frame = NSMakeRect(38, 56, 160, 40)
        comparison.font = .monospacedDigitSystemFont(ofSize: 28, weight: .semibold)
        comparison.textColor = ClientTheme.blue
        comparison.isHidden = true
        computersView.addSubview(comparison)

        status.frame = NSMakeRect(38, 70, 524, 54)
        status.font = .systemFont(ofSize: 12.5, weight: .medium)
        computersView.addSubview(status)

        detail.frame = NSMakeRect(38, 22, 524, 42)
        detail.font = .systemFont(ofSize: 11.5)
        detail.textColor = ClientTheme.dim
        computersView.addSubview(detail)

        root.addSubview(computersView)

        // Tab 1 · Host (HostPanel embutido na mesma janela 600×700)
        hostPanel.embed(in: hostView, ownerWindow: window)
        hostPanel.onStatusChanged = { [weak self] in self?.refreshChrome() }
        hostPanel.onOpenRequested = { [weak self] in
            guard let self else { return }
            self.hostPrepared = true
            self.tabs.selectedSegment = 1
            self.switchTab()
        }
        hostView.isHidden = true
        root.addSubview(hostView)

        // Tab 2 · Preferências (layout unificado 600×700)
        let prefCardA = ClientSurface(frame: NSMakeRect(20, 316, 560, 254), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        preferencesView.addSubview(prefCardA)

        let prefTitleA = NSTextField(labelWithString: "Áudio, tela e controles")
        prefTitleA.frame = NSMakeRect(38, 536, 320, 20)
        prefTitleA.font = .systemFont(ofSize: 14, weight: .semibold)
        prefTitleA.textColor = ClientTheme.text
        preferencesView.addSubview(prefTitleA)

        overlayOption.frame = NSMakeRect(378, 535, 184, 22)
        overlayOption.target = self
        overlayOption.action = #selector(optionChanged)
        overlayOption.toolTip = "Exibir métricas em tempo real sobre o vídeo (Ctrl+Alt+Shift+O na janela do player)"
        preferencesView.addSubview(overlayOption)

        let prefSubA = NSTextField(labelWithString: "Preferências mantidas entre conexões.")
        prefSubA.frame = NSMakeRect(38, 512, 480, 16)
        prefSubA.font = .systemFont(ofSize: 12)
        prefSubA.textColor = ClientTheme.dim
        preferencesView.addSubview(prefSubA)

        let persistentOrder = [0, 5, 6, 4]
        for (row, idx) in persistentOrder.enumerated() {
            let opt = options[idx]
            opt.frame = NSMakeRect(38, 464 - CGFloat(row * 34), 524, 24)
            opt.target = self
            opt.action = #selector(optionChanged)
            preferencesView.addSubview(opt)
        }

        let prefCardB = ClientSurface(frame: NSMakeRect(20, 16, 560, 284), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        preferencesView.addSubview(prefCardB)

        let prefTitleB = NSTextField(labelWithString: "Recursos temporários desta conexão")
        prefTitleB.frame = NSMakeRect(38, 266, 340, 20)
        prefTitleB.font = .systemFont(ofSize: 14, weight: .semibold)
        prefTitleB.textColor = ClientTheme.text
        preferencesView.addSubview(prefTitleB)

        resetAccess.target = self
        resetAccess.action = #selector(clearTemporaryAccess)
        resetAccess.frame = NSMakeRect(424, 260, 138, 28)
        resetAccess.toolTip = "Desativar microfone, câmeras e texto para a próxima conexão"
        preferencesView.addSubview(resetAccess)

        let prefSubB = NSTextField(labelWithString: "Desativados automaticamente ao trocar de PC ou modo.")
        prefSubB.frame = NSMakeRect(38, 242, 380, 16)
        prefSubB.font = .systemFont(ofSize: 11.5)
        prefSubB.textColor = ClientTheme.dim
        preferencesView.addSubview(prefSubB)

        let tempOrder = [1, 2, 3, 7]
        for (row, idx) in tempOrder.enumerated() {
            let opt = options[idx]
            opt.frame = NSMakeRect(38, 194 - CGFloat(row * 34), 524, 24)
            opt.target = self
            opt.action = #selector(authorize)
            preferencesView.addSubview(opt)
        }

        let privacyNote = NSTextField(wrappingLabelWithString: "Texto copiado pode incluir senhas e substituir o conteúdo nos dois aparelhos. O PC também precisa permitir cada recurso.")
        privacyNote.frame = NSMakeRect(38, 30, 524, 34)
        privacyNote.font = .systemFont(ofSize: 11.5)
        privacyNote.textColor = ClientTheme.dim
        preferencesView.addSubview(privacyNote)

        preferencesView.isHidden = true
        root.addSubview(preferencesView)

        // Barra inferior fixa (Diagnóstico + Conectar — visível em Computadores e Preferências)
        let bottomBar = ClientSurface(frame: NSMakeRect(0, 0, 600, 56), fill: ClientTheme.card)
        let bottomLine = ClientSurface(frame: NSMakeRect(0, 55, 600, 1), fill: ClientTheme.line)
        clientFooter.addSubview(bottomBar)
        clientFooter.addSubview(bottomLine)

        diagnostics.button.frame = NSMakeRect(20, 12, 136, 32)
        clientFooter.addSubview(diagnostics.button)

        button.frame = NSMakeRect(438, 12, 142, 32)
        button.bezelColor = ClientTheme.blue
        button.target = self
        button.action = #selector(connect)
        button.keyEquivalent = "\r"
        clientFooter.addSubview(button)

        root.addSubview(clientFooter)

        options[0].state = .on
        for i in [5,6] { options[i].state = UserDefaults.standard.bool(forKey: "disabled-\(i)") ? .off : .on }
        overlayOption.state = UserDefaults.standard.bool(forKey: "streamOverlay") ? .on : .off
        uiBuilt = true
        syncComboBox()
        rebuildSavedList()
        Timer.scheduledTimer(withTimeInterval: 0.35, repeats: true) { [weak self] _ in self?.pollText() }
        changeMode()
        scan()
        Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in self?.scan() }
        window.initialFirstResponder = ip
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    @objc func selectManual() {
        unsaved = false
        changeMode()
    }
    @objc func selectGuest() {
        unsaved = false
        manual.state = .off
        changeMode()
    }
    @objc func changeMode() {
        discardGrants()
        clearRetry()
        if manual.state == .on { guest.state = .off }
        if !unsaved { token.stringValue = "" }
        token.placeholderString = guest.state == .on ? "Senha de visualização" : "Código ou deixe em branco se já salvou"
        token.isHidden = manual.state == .off && guest.state == .off
        for option in options.dropFirst(2) { option.isEnabled = token.isHidden }
        if !token.isHidden {
            for index in [2,3,4,7] { options[index].state = .off }
        }
        detail.stringValue = token.isHidden ? "Texto copiado pode incluir senhas e substituir o conteúdo nos dois aparelhos. O PC também precisa permitir cada recurso." : "O modo manual aceita apenas áudio e microfone."
        options[1].isEnabled = guest.state == .off
        if guest.state == .on {
            options[1].state = .off
            detail.stringValue = "A senha permite somente visualização. O aparelho não será registrado."
            show("Informe o IP e a senha de visualização do Mac.")
            refreshChrome()
            return
        }
        show(token.isHidden ? "Ative o compartilhamento no computador. Na primeira conexão, confira os números e escolha o acesso no PC." : "Use o código do agente ou o pareamento já salvo para este IP.")
        refreshChrome()
    }

    func scan() {
        guard process == nil, !scanning else { return }
        scanning = true
        let p = Process(), output = Pipe()
        p.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
        p.arguments = ["nearby"]
        p.standardOutput = output
        do { try p.run() } catch {
            scanning = false
            hint.stringValue = "Busca indisponível. Digite o IP do PC."
            return
        }
        DispatchQueue.global().async {
            let data = output.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            let hosts = String(decoding: data, as: UTF8.self).split(separator: "\n").map(String.init)
            DispatchQueue.main.async {
                self.scanning = false
                guard self.process == nil else { return }
                self.discoveredHosts = hosts
                self.syncComboBox()
                self.rebuildSavedList()
                if hosts.isEmpty {
                    self.hint.stringValue = self.savedDevices.devices.isEmpty
                        ? "Buscando PCs… Você também pode digitar o IP do computador."
                        : "Nenhum PC novo na LAN. Use seus dispositivos salvos acima ou digite um IP."
                } else if hosts.contains(self.ip.stringValue) {
                    self.hint.stringValue = "PC disponível na rede local"
                } else {
                    self.hint.stringValue = "Escolha um dos PCs disponíveis na lista."
                }
                self.refreshChrome()
            }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
    func applicationWillTerminate(_ notification: Notification) {
        hostPanel.stop()
        if let p = process, p.isRunning { p.terminate() }
    }

    func show(_ message: String, error: Bool = false) {
        comparison.isHidden = true
        status.textColor = error ? ClientTheme.danger : ClientTheme.text
        status.stringValue = message
        refreshChrome()
    }

    func sessionEnvironment() -> [String:String] {
        func selected(_ index: Int) -> Bool {
            guard options[index].state == .on else { return false }
            if guest.state == .on { return index == 0 }
            if !token.isHidden { return index <= 1 }
            return true
        }
        return [
            "PATH": "/opt/homebrew/bin:/usr/bin:/bin", "STREAM_NATIVE": "1",
            "STREAM_ACCEPT": VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC) ? "h264,hevc,10bit" : "h264",
            // The Xbox option authorizes virtual reports only. An inherited
            // STREAM_PAD must not turn a controller into keyboard/mouse input.
            "STREAM_PAD": "0",
            "STREAM_VIRTUAL_PAD": selected(5) ? "1" : "0",
            "STREAM_RUMBLE": selected(6) ? "1" : "0",
            "STREAM_MOUSE": guest.state == .on ? "off" : "absolute", "STREAM_LISTEN": selected(0) ? "1" : "0",
            "STREAM_MIC": selected(1) ? "1" : "0",
            "STREAM_NEARBY_EXTRAS": token.isHidden ? "1" : "0",
            "STREAM_CLIPBOARD": selected(2) ? "1" : "0",
            "STREAM_CAMERA_APPS": selected(7) ? "1" : "0",
            "STREAM_PREVIEW": selected(3) ? "1" : "0",
            "STREAM_SELECTED_SCREEN": selected(4) ? "1" : "0",
            "STREAM_OVERLAY": overlayOption.state == .on ? "1" : "0"
        ]
    }

    @objc func connect() {
        if let p = process {
            if p.isRunning { p.terminate() }
            stopExtras()
            stage = "cancelled"
            button.isEnabled = false
            return
        }
        guard !awaitingPermission else { return }
        guard grantsMatchDestination() else { destinationChanged(); return }
        let host = ip.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let destination = StreamAddress(host), !token.isHidden || destination.isLocal else {
            show("Use IPv4 ou IPv6 local sem a porta, como 192.168.1.10 ou fd12::10.", error:true)
            ip.selectText(nil)
            return
        }
        guard let code = AccessForm.code(token.isHidden ? "" : token.stringValue,guest:guest.state == .on) else {
            show(guest.state == .on ? AccessForm.passwordHint : "Confira o convite. Para usar uma senha, selecione Entrar com senha.", error:true)
            token.selectText(nil)
            return
        }
        let p = Process(), input = Pipe(), output = Pipe()
        p.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
        guard let arguments = nearbyArguments(destination.endpoint) else { clearRetry(); return }
        p.arguments = token.isHidden ? arguments : ["mac-client", destination.endpoint, destination.record]
        p.environment = ProcessInfo.processInfo.environment.merging(sessionEnvironment()) { _, new in new }
        p.standardInput = input
        p.standardOutput = output
        do { try p.run() } catch {
            show("Falha ao iniciar o cliente. " + error.localizedDescription, error: true)
            return
        }
        for i in [5,6] { UserDefaults.standard.set(options[i].state == .off, forKey: "disabled-\(i)") }
        UserDefaults.standard.set(overlayOption.state == .on, forKey: "streamOverlay")
        clearRetry()
        peerCertificate = nil
        process = p
        resetAccess.isEnabled = false
        notes.removeAll()
        detail.stringValue = ""
        options.forEach { $0.isEnabled = false }
        overlayOption.isEnabled = false
        rebuildSavedList()
        let nearby = token.isHidden
        nearbyEndpoint = nearby ? destination.endpoint : nil
        if nearby { pipe = input.fileHandleForWriting }
        stage = ""
        unsaved = false
        ip.stringValue = host
        ip.isEnabled = false
        token.isEnabled = false
        guest.isEnabled = false
        manual.isEnabled = false
        button.title = "Cancelar"
        button.keyEquivalent = ""
        show("Iniciando conexão…")
        if guest.state == .on { token.stringValue = "" }
        let data = Data((code + "\n").utf8)
        DispatchQueue.global().async {
            try? input.fileHandleForWriting.write(contentsOf: data)
            if !nearby { input.fileHandleForWriting.closeFile() }
            var buffer = Data()
            // A pipe read can split a line or return several status events.
            while true {
                let chunk = output.fileHandleForReading.availableData
                if chunk.isEmpty { break }
                buffer.append(chunk)
                while let end = buffer.firstIndex(of: 10) {
                    let event = String(decoding: buffer[..<end], as: UTF8.self)
                    buffer.removeSubrange(...end)
                    DispatchQueue.main.async { self.update(event) }
                }
            }
            p.waitUntilExit()
            DispatchQueue.main.async { self.finish(p.terminationStatus == 0) }
        }
    }

    func update(_ event: String) {
        if stage == "cancelled" { return }
        if event.hasPrefix("peer-cert ") {
            let digest = event.dropFirst(10)
            peerCertificate = digest.utf8.count == 64 && digest.allSatisfy({ $0.isHexDigit }) ? String(digest) : nil
            return
        }
        if devices(event) { return }
        if event.hasPrefix("compare ") {
            stage = "compare"
            if uiBuilt { tabs.selectedSegment = 0; switchTab() }
            show("Compare os números. Se coincidirem, confirme o registro e o tipo de acesso no computador.")
            comparison.stringValue = String(event.dropFirst(8))
            comparison.isHidden = false
            refreshChrome()
            return
        }
        switch event {
        case "room-observer": show("Sala · observando, sem controle"); return
        case "room-control": show("Sala · controle concedido pelo computador"); return
        case "mouse-only": note("Visualização ou mouse limitado pelo computador."); return
        case "desktop": note("Controle sujeito à autorização do computador • Ctrl+Alt+Shift+Q para sair"); return
        case "negotiating": show("Verificando recursos do PC…")
        case "looking": show("Procurando o computador…")
        case "retry-refused": show("O pareamento anterior não está disponível.")
        case "trusted": show("Verificando acesso salvo…")
        case "saving": show("Salvando o acesso nas Chaves…")
        case "vault": show("Buscando o pareamento salvo no Mac…")
        case "code": show("Verificando o formato do código…")
        case "connecting": show("Conectando a \(ip.stringValue) na porta 4343…")
        case "auth": show("PC encontrado. Verificando o pareamento…")
        case "authenticated":
            UserDefaults.standard.set(ip.stringValue, forKey: "ip")
            show("Pareamento aceito. Iniciando áudio e vídeo…")
        case "unsaved": unsaved = true; return
        case "connected":
            button.title = "Desconectar"
            if !unsaved { token.stringValue = "" }
            if guest.state == .off && !unsaved {
                let fp = token.isHidden ? peerCertificate : nil
                let manualRec = token.isHidden ? nil : StreamAddress(ip.stringValue)?.record
                savedDevices.remember(address: ip.stringValue, fingerprint: fp, manualRecord: manualRec)
                syncComboBox()
                rebuildSavedList()
            }
            show("Conectado a \(ip.stringValue)." + (unsaved ? " Não foi possível salvar o código. Use-o novamente na próxima conexão." : ""))
        case "certificate": break
        default: return
        }
        stage = event
        refreshChrome()
    }

    func finish(_ success: Bool) {
        let certificate = peerCertificate
        peerCertificate = nil
        let failedEndpoint = nearbyEndpoint
        nearbyEndpoint = nil
        stopExtras()
        options.forEach { $0.isEnabled = true }
        overlayOption.isEnabled = true
        resetAccess.isEnabled = true
        changeMode()
        process = nil
        ip.isEnabled = true
        token.isEnabled = true
        button.isEnabled = true
        guest.isEnabled = true
        manual.isEnabled = true
        button.title = "Conectar"
        button.keyEquivalent = "\r"
        rebuildSavedList()
        if stage == "cancelled" { show("Conexão encerrada."); return }
        if success { show(unsaved ? "Sessão encerrada. O código não foi salvo." : "Sessão encerrada."); return }
        // The nearby client emits connected only after saving/loading the pairing
        // and authenticating. An interrupted negotiation is not a live session.
        if stage == "connected", !unsaved, token.isHidden, let failedEndpoint, let certificate,
           StreamAddress(ip.stringValue)?.endpoint == failedEndpoint {
            retry = (failedEndpoint, certificate, options[4].state == .on)
            if options[4].state == .on { options[4].isEnabled = false }
            button.title = "Reconectar"
            show("Sessão interrompida em " + ip.stringValue + ". Reconecte para tentar de novo. Autorize novamente os recursos temporários que quiser usar.", error: true)
            return
        }
        if guest.state == .on && ["code","auth","connecting"].contains(stage) {
            show("Confira o IP, a senha e o modo de visualização no Mac.", error:true)
            return
        }
        let message: String
        switch stage {
        case "negotiating": message = "O PC não confirmou os recursos. Verifique a tela selecionada e a versão do launcher."
        case "looking": message = "Ative o compartilhamento no computador e confira as portas UDP 4343 e 4344."
        case "compare": message = "Pedido recusado ou expirado. Tente conectar outra vez."
        case "retry-refused": message = "O computador mudou ou perdeu o pareamento. Confira o IP antes de iniciar outra conexão."
        case "trusted": message = "No Mac, escolha Registrar outro aparelho. No Windows, confira o acesso em Gerenciar acessos."
        case "saving": message = "Não foi possível concluir o pareamento. Confira as Chaves do Mac e tente novamente."
        case "vault": message = "Não encontrei um pareamento acessível para esse IP. Cole o código ou confira o acesso às Chaves do Mac."
        case "code": message = "Código inválido ou incompleto. Copie o código inteiro gerado no Windows."
        case "connecting": message = "Sem resposta de \(ip.stringValue). Confira o IP, a rede, a porta UDP 4343 e se o host está disponível."
        case "certificate": message = "O certificado do PC não corresponde ao pareamento. Confira o IP e o código desse computador."
        case "auth": message = "O PC não confirmou o pareamento. Confira se o código está correto e se o acesso ainda está autorizado."
        case "authenticated": message = "Pareamento aceito, mas não foi possível iniciar o áudio ou o vídeo."
        case "connected": message = "A sessão foi interrompida. Confira a rede e o player antes de reconectar."
        default: message = "O cliente encerrou antes de iniciar a conexão."
        }
        show(message, error: true)
        if !token.isHidden, ["code", "auth", "certificate", "vault"].contains(stage) { token.selectText(nil) }
    }
}

let client = Client()
#if CLIENT_TEST
ClientTest.run(client)
#else
app.delegate = client
app.run()
#endif
