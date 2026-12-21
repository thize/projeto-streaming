import Cocoa
import VideoToolbox
import AVFoundation
import CoreImage
import Darwin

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

if CommandLine.arguments.dropFirst().elementsEqual(["--check-permissions"]) {
    let flags = ["screenCapture": CGPreflightScreenCaptureAccess(),
                 "accessibility": AXIsProcessTrusted()]
    let json = try JSONEncoder().encode(flags)
    print(String(decoding: json, as: UTF8.self))
    exit(0)
}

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
    var defaults = UserDefaults.standard
    private var localAddresses: Set<String> = []
    private var discoveredNames: [String: String] = [:]
    private var discoveredHasPassword: [String: Bool] = [:]

    func localComputerName() -> String {
        if let name = Host.current().localizedName?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty {
            return String(name.prefix(48))
        }
        return "Mac"
    }

    private func detectLocalAddresses() -> Set<String> {
        var result = Set<String>(["127.0.0.1", "::1"])
        var list: UnsafeMutablePointer<ifaddrs>?
        if getifaddrs(&list) == 0 {
            defer { freeifaddrs(list) }
            var item = list
            while let entry = item?.pointee {
                item = entry.ifa_next
                guard let addr = entry.ifa_addr,
                      addr.pointee.sa_family == AF_INET || addr.pointee.sa_family == AF_INET6 else { continue }
                var buf = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                if getnameinfo(addr, socklen_t(addr.pointee.sa_len), &buf, socklen_t(buf.count), nil, 0, NI_NUMERICHOST) == 0 {
                    result.insert(String(cString: buf))
                }
            }
        }
        return result
    }

    func launchArguments(endpoint: String, record: String) -> [String] {
        if useHostPassword.state == .on {
            return ["connect-password", endpoint, localComputerName()]
        }
        if !token.isHidden {
            return ["mac-client", endpoint, record]
        }
        return ["connect-artemis", endpoint, localComputerName()]
    }

    static func formatPIN(_ raw: String) -> String {
        raw.map(String.init).joined(separator: " ")
    }

    func controlTextDidChange(_ notification: Notification) { destinationChanged() }
    func comboBoxSelectionDidChange(_ notification: Notification) { destinationChanged() }

    private func destinationChanged() {
        guard process == nil else { return }
        clearRetry()
        refreshChrome()
    }

    private var awaitingPermission = false
    private var settingsOpen = false

    private var selectedEndpoint: String? {
        StreamAddress(ip.stringValue.trimmingCharacters(in: .whitespacesAndNewlines))?.endpoint
    }

    private func clearRetry() {
        guard retryEndpoint != nil else { return }
        retry = nil
        button.title = "Conectar"
    }

    let window = NSWindow(contentRect: NSMakeRect(0, 0, 600, 700),
                          styleMask: [.titled, .closable, .miniaturizable],
                          backing: .buffered, defer: false)
    let hostPanel = HostPanel()
    let diagnostics = Diagnostics()
    var savedDevices = SavedDeviceStore()
    var discoveredHosts = [String]()
    @objc func share() { hostPanel.open() }

    let ip = NSComboBox(frame: NSMakeRect(38, 338, 396, 28))
    let useHostPassword = NSButton(checkboxWithTitle: "Usar senha permanente do host", target: nil, action: nil)
    let hostPasswordField = NSSecureTextField(frame: NSMakeRect(38, 280, 524, 26))
    let heading = NSTextField(labelWithString: "Conectar a um Host")
    let hint = NSTextField(labelWithString: "Buscando hosts na rede local…")
    let guest = NSButton(checkboxWithTitle: "Entrar com senha legada (só ver)", target: nil, action: nil)
    let manual = NSButton(checkboxWithTitle: "Convite manual legado", target: nil, action: nil)
    var scanning = false
    let token = NSSecureTextField(frame: NSMakeRect(38, 66, 524, 26))
    let comparison = NSTextField(labelWithString: "")
    let status = NSTextField(wrappingLabelWithString: "")
    let button = NSButton(title: "Conectar", target: nil, action: nil)

    private let tabs = NSSegmentedControl(labels: ["Cliente", "Host"], trackingMode: .selectOne, target: nil, action: nil)
    private let settingsButton = NSButton(title: "⚙ Config.", target: nil, action: nil)
    private let computersView = NSView(frame: NSMakeRect(0, 56, 600, 590))
    private let hostView = NSView(frame: NSMakeRect(0, 0, 600, 646))
    private let preferencesView = NSView(frame: NSMakeRect(0, 56, 600, 590))
    private let clientFooter = NSView(frame: NSMakeRect(0, 0, 600, 56))
    private let hostPinBanner = ClientSurface(frame: NSMakeRect(20, 540, 560, 42), fill: ClientTheme.accentSoft, border: ClientTheme.blue, radius: 8)
    private let hostPinBannerLabel = NSTextField(labelWithString: "Pedido de pareamento recebido no Host.")
    private let hostPinBannerBtn = NSButton(title: "Digitar PIN →", target: nil, action: nil)
    private let savedCountLabel = NSTextField(labelWithString: "0 salvos")
    private let savedScroll = NSScrollView(frame: NSMakeRect(36, 420, 528, 86))
    private let savedListContainer = NSView(frame: NSMakeRect(0, 0, 512, 86))
    private let statusPill = NSTextField(labelWithString: "● Pronto")
    private let scanButton = NSButton(title: "Buscar", target: nil, action: nil)
    private var statusCard: ClientSurface?
    private var uiBuilt = false
    var process: Process?
    var stage = ""
    private var lastErrorLine = ""
    var unsaved = false
    let options = [
        "Ouvir som do computador",
        "Enviar microfone • F8",
        "Sincronizar texto (clipboard)",
        "Webcam prévia (160×90)",
        "Exigir monitor específico no host",
        "Controles Xbox (até 4)",
        "Vibração",
        "Webcam via OBS (640×360)"
    ].map { NSButton(checkboxWithTitle: $0, target: nil, action: nil) }
    let overlayOption = NSButton(checkboxWithTitle: "Overlay de stats", target: nil, action: nil)
    static let resolutionOptions: [(title: String, key: String, w: Int, h: Int)] = [
        ("Nativa do host", "native", 0, 0),
        ("720p (1280×720)", "720p", 1280, 720),
        ("1080p (1920×1080)", "1080p", 1920, 1080),
        ("1440p (2560×1440)", "1440p", 2560, 1440),
        ("4K (3840×2160)", "4k", 3840, 2160)
    ]
    static let fpsOptions: [(title: String, value: Int)] = [
        ("30 fps", 30), ("60 fps", 60), ("90 fps", 90), ("120 fps", 120), ("144 fps", 144)
    ]
    static let bitrateOptions: [(title: String, kbps: Int)] = [
        ("Automático", 0), ("4 Mbps", 4000), ("8 Mbps", 8000), ("12 Mbps", 12000),
        ("20 Mbps", 20000), ("35 Mbps", 35000), ("50 Mbps", 50000), ("80 Mbps", 80000)
    ]
    static let codecOptions: [(title: String, key: String)] = [
        ("Automático", "auto"), ("H.264", "h264"), ("HEVC (H.265)", "hevc"), ("AV1", "av1")
    ]
    static let mouseModeOptions: [(title: String, key: String)] = [
        ("Mouse: Desktop remoto (0 ms)", "absolute"),
        ("Mouse: Relativo (jogos)", "relative")
    ]
    let sessionModeControl = NSSegmentedControl(labels: ["🖥 Normal (Desktop)", "🎮 Jogo"], trackingMode: .selectOne, target: nil, action: nil)
    private let sessionModeHint = NSTextField(labelWithString: "Textos nítidos 4:4:4 · Mouse 0 ms")
    let resolutionPopup = NSPopUpButton()
    let fpsPopup = NSPopUpButton()
    let bitratePopup = NSPopUpButton()
    let codecPopup = NSPopUpButton()
    let hdrOption = NSButton(checkboxWithTitle: "HDR / 10 bits", target: nil, action: nil)
    let matchDisplayOption = NSButton(checkboxWithTitle: "Ajustar tela do host", target: nil, action: nil)
    let yuv444Option = NSButton(checkboxWithTitle: "Texto nítido (YUV 4:4:4)", target: nil, action: nil)
    let vsyncOption = NSButton(checkboxWithTitle: "VSync (evita tearing)", target: nil, action: nil)
    let audioFecOption = NSButton(checkboxWithTitle: "Áudio FEC (sem cortes)", target: nil, action: nil)
    let fullscreenOption = NSButton(checkboxWithTitle: "Iniciar em tela cheia (Ctrl+Alt+Shift+X)", target: nil, action: nil)
    let fullscreenPrefOption = NSButton(checkboxWithTitle: "Tela cheia", target: nil, action: nil)
    let mouseModePopup = NSPopUpButton()
    private let videoSummaryLabel = NSTextField(labelWithString: "")
    private let adjustVideoButton = NSButton(title: "Ajustar ⚙", target: nil, action: nil)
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

    func clientVideoSummary() -> String {
        let rIdx = max(0, min(Self.resolutionOptions.count - 1, resolutionPopup.indexOfSelectedItem))
        let fIdx = max(0, min(Self.fpsOptions.count - 1, fpsPopup.indexOfSelectedItem))
        let bIdx = max(0, min(Self.bitrateOptions.count - 1, bitratePopup.indexOfSelectedItem))
        let cIdx = max(0, min(Self.codecOptions.count - 1, codecPopup.indexOfSelectedItem))
        let mIdx = max(0, min(Self.mouseModeOptions.count - 1, mouseModePopup.indexOfSelectedItem))
        let res = rIdx == 0 ? "Nativa" : Self.resolutionOptions[rIdx].key.uppercased()
        let bitrate = bIdx == 0 ? "Auto" : Self.bitrateOptions[bIdx].title
        let codec = cIdx == 0 ? "Auto" : Self.codecOptions[cIdx].key.uppercased()
        let hdr = hdrOption.state == .on ? " · HDR" : ""
        let fs = fullscreenOption.state == .on ? " · Tela cheia" : ""
        let mode = sessionModeControl.selectedSegment == 1 ? "Jogo" : "Normal"
        let chroma = yuv444Option.state == .on ? "4:4:4" : "4:2:0"
        let mouse = Self.mouseModeOptions[mIdx].key == "relative" ? "Mouse rel." : "Mouse 0 ms"
        return "\(mode) · \(res) · \(Self.fpsOptions[fIdx].title) · \(bitrate) · \(codec) · \(chroma)\(hdr)\(fs) · \(mouse)"
    }

    private func ensureClientPopupsPopulated() {
        if resolutionPopup.numberOfItems == 0 {
            resolutionPopup.addItems(withTitles: Self.resolutionOptions.map(\.title))
            fpsPopup.addItems(withTitles: Self.fpsOptions.map(\.title))
            fpsPopup.selectItem(at: 1)
            bitratePopup.addItems(withTitles: Self.bitrateOptions.map(\.title))
            codecPopup.addItems(withTitles: Self.codecOptions.map(\.title))
            mouseModePopup.addItems(withTitles: Self.mouseModeOptions.map(\.title))
        }
    }

    func loadPersistedClientSettings() {
        ensureClientPopupsPopulated()
        let rKey = defaults.string(forKey: "client.resolution") ?? "native"
        if let idx = Self.resolutionOptions.firstIndex(where: { $0.key == rKey }) {
            resolutionPopup.selectItem(at: idx)
        }
        let fpsVal = defaults.object(forKey: "client.fps") as? Int ?? 60
        if let idx = Self.fpsOptions.firstIndex(where: { $0.value == fpsVal }) {
            fpsPopup.selectItem(at: idx)
        } else {
            fpsPopup.selectItem(at: 1)
        }
        let brVal = defaults.integer(forKey: "client.bitrate")
        if let idx = Self.bitrateOptions.firstIndex(where: { $0.kbps == brVal }) {
            bitratePopup.selectItem(at: idx)
        }
        let cKey = defaults.string(forKey: "client.codec") ?? "auto"
        if let idx = Self.codecOptions.firstIndex(where: { $0.key == cKey }) {
            codecPopup.selectItem(at: idx)
        }
        hdrOption.state = defaults.bool(forKey: "client.hdr") ? .on : .off
        matchDisplayOption.state = defaults.bool(forKey: "client.matchDisplay") ? .on : .off
        let modeKey = defaults.string(forKey: "client.sessionMode") ?? "desktop"
        sessionModeControl.selectedSegment = modeKey == "game" ? 1 : 0
        yuv444Option.state = (defaults.object(forKey: "client.yuv444") as? Bool ?? (modeKey != "game")) ? .on : .off
        vsyncOption.state = defaults.bool(forKey: "client.vsync") ? .on : .off
        let fsOn = defaults.bool(forKey: "client.fullscreen")
        fullscreenOption.state = fsOn ? .on : .off
        fullscreenPrefOption.state = fsOn ? .on : .off
        audioFecOption.state = (defaults.object(forKey: "client.audioFec") as? Bool ?? true) ? .on : .off
        let mKey = defaults.string(forKey: "client.mouseMode") ?? "absolute"
        if let idx = Self.mouseModeOptions.firstIndex(where: { $0.key == mKey }) {
            mouseModePopup.selectItem(at: idx)
        }
        options[0].state = (defaults.object(forKey: "client.audio") as? Bool ?? true) ? .on : .off
        options[1].state = defaults.bool(forKey: "client.mic") ? .on : .off
        options[2].state = defaults.bool(forKey: "client.clipboard") ? .on : .off
        options[3].state = defaults.bool(forKey: "client.cameraPreview") ? .on : .off
        options[4].state = defaults.bool(forKey: "client.requireScreen") ? .on : .off
        options[5].state = (defaults.object(forKey: "client.gamepads") as? Bool ?? (defaults.bool(forKey: "disabled-5") ? false : true)) ? .on : .off
        options[6].state = (defaults.object(forKey: "client.rumble") as? Bool ?? (defaults.bool(forKey: "disabled-6") ? false : true)) ? .on : .off
        options[7].state = defaults.bool(forKey: "client.cameraObs") ? .on : .off
        overlayOption.state = (defaults.object(forKey: "client.overlay") as? Bool ?? defaults.bool(forKey: "streamOverlay")) ? .on : .off
    }

    func savePersistedClientSettings() {
        ensureClientPopupsPopulated()
        let rIdx = max(0, min(Self.resolutionOptions.count - 1, resolutionPopup.indexOfSelectedItem))
        let fIdx = max(0, min(Self.fpsOptions.count - 1, fpsPopup.indexOfSelectedItem))
        let bIdx = max(0, min(Self.bitrateOptions.count - 1, bitratePopup.indexOfSelectedItem))
        let cIdx = max(0, min(Self.codecOptions.count - 1, codecPopup.indexOfSelectedItem))
        let mIdx = max(0, min(Self.mouseModeOptions.count - 1, mouseModePopup.indexOfSelectedItem))
        defaults.set(Self.resolutionOptions[rIdx].key, forKey: "client.resolution")
        defaults.set(Self.fpsOptions[fIdx].value, forKey: "client.fps")
        defaults.set(Self.bitrateOptions[bIdx].kbps, forKey: "client.bitrate")
        defaults.set(Self.codecOptions[cIdx].key, forKey: "client.codec")
        defaults.set(hdrOption.state == .on, forKey: "client.hdr")
        defaults.set(matchDisplayOption.state == .on, forKey: "client.matchDisplay")
        defaults.set(sessionModeControl.selectedSegment == 1 ? "game" : "desktop", forKey: "client.sessionMode")
        defaults.set(yuv444Option.state == .on, forKey: "client.yuv444")
        defaults.set(vsyncOption.state == .on, forKey: "client.vsync")
        defaults.set(fullscreenOption.state == .on, forKey: "client.fullscreen")
        defaults.set(audioFecOption.state == .on, forKey: "client.audioFec")
        defaults.set(Self.mouseModeOptions[mIdx].key, forKey: "client.mouseMode")
        defaults.set(options[0].state == .on, forKey: "client.audio")
        defaults.set(options[1].state == .on, forKey: "client.mic")
        defaults.set(options[2].state == .on, forKey: "client.clipboard")
        defaults.set(options[3].state == .on, forKey: "client.cameraPreview")
        defaults.set(options[4].state == .on, forKey: "client.requireScreen")
        defaults.set(options[5].state == .on, forKey: "client.gamepads")
        defaults.set(options[6].state == .on, forKey: "client.rumble")
        defaults.set(options[7].state == .on, forKey: "client.cameraObs")
        defaults.set(overlayOption.state == .on, forKey: "client.overlay")
        defaults.set(overlayOption.state == .on, forKey: "streamOverlay")
    }

    @objc func authorize(_ sender: NSButton) {
        savePersistedClientSettings()
        if sender === options[7] && sender.state == .on { options[3].state = .off }
        if sender === options[3] && sender.state == .on { options[7].state = .off }
        savePersistedClientSettings()
        guard sender.state == .on, sender === options[1] || sender === options[3] || sender === options[7] else {
            refreshChrome()
            return
        }
        requestGrant(sender) { kind, complete in
            AVCaptureDevice.requestAccess(for: kind) { allowed in
                DispatchQueue.main.async {
                    complete(allowed && AVCaptureDevice.default(for: kind) != nil)
                }
            }
        }
    }

    func requestGrant(_ sender: NSButton, request: (AVMediaType, @escaping (Bool) -> Void) -> Void) {
        guard process == nil, sender.state == .on else { return }
        if sender === options[2] { savePersistedClientSettings(); return }
        awaitingPermission = true
        let kind: AVMediaType = sender === options[1] ? .audio : .video
        button.isEnabled = false
        request(kind) { allowed in
            self.awaitingPermission = false
            self.button.isEnabled = true
            if !allowed {
                sender.state = .off
                self.savePersistedClientSettings()
                self.show("Dispositivo ausente ou acesso negado em Privacidade e Segurança.", error: true)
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

    @objc private func switchTab() {
        settingsOpen = false
        applyViewVisibility()
    }
    @objc private func toggleSettings() {
        settingsOpen.toggle()
        applyViewVisibility()
    }
    @objc private func jumpToHostPin() {
        tabs.selectedSegment = 1
        settingsOpen = false
        applyViewVisibility()
        hostPanel.focusPinField()
    }
    private func applyViewVisibility() {
        let onHost = tabs.selectedSegment == 1
        computersView.isHidden = onHost || settingsOpen
        preferencesView.isHidden = onHost || !settingsOpen
        hostView.isHidden = !onHost
        clientFooter.isHidden = onHost
        button.isHidden = settingsOpen
        hostPanel.setSettingsVisible(onHost && settingsOpen)
        settingsButton.title = settingsOpen ? "← Voltar" : "⚙ Config."
        refreshChrome()
    }

    @objc private func optionChanged() {
        savePersistedClientSettings()
        refreshChrome()
    }
    @objc func toggleFullscreenOption(_ sender: NSButton) {
        let on = sender.state == .on
        fullscreenOption.state = on ? .on : .off
        fullscreenPrefOption.state = on ? .on : .off
        savePersistedClientSettings()
        refreshChrome()
    }
    @objc func sessionModeChanged() {
        ensureClientPopupsPopulated()
        let isGame = sessionModeControl.selectedSegment == 1
        yuv444Option.state = isGame ? .off : .on
        mouseModePopup.selectItem(at: isGame ? 1 : 0)
        vsyncOption.state = .off
        audioFecOption.state = .on
        savePersistedClientSettings()
        refreshChrome()
    }
    @objc private func toggleUseHostPassword() {
        if useHostPassword.state == .on {
            manual.state = .off
            guest.state = .off
            token.isHidden = true
            token.stringValue = ""
            hostPasswordField.isHidden = false
            window.makeFirstResponder(hostPasswordField)
        } else {
            hostPasswordField.isHidden = true
            hostPasswordField.stringValue = ""
        }
        refreshChrome()
    }
    @objc private func scanNow() { scan() }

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
            let empty = NSTextField(wrappingLabelWithString: "Nenhum computador salvo ainda. Digite o IP acima para parear uma vez (com PIN ou senha permanente).")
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
            row.addSubview(dot)

            let star = NSButton(title: dev.favorite ? "★" : "☆", target: self, action: #selector(toggleSavedFavorite(_:)))
            star.tag = idx
            star.isBordered = false
            star.frame = NSMakeRect(22, 4, 22, 22)
            star.font = .systemFont(ofSize: 13)
            star.contentTintColor = dev.favorite ? .systemOrange : ClientTheme.dim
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
        ip.stringValue = dev.address
        useHostPassword.state = .off
        hostPasswordField.isHidden = true
        guest.state = .off
        manual.state = (dev.manualRecord != nil && dev.fingerprint == nil) ? .on : .off
        changeMode()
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
        alert.informativeText = "O dispositivo e o vínculo salvo neste Mac serão removidos."
        alert.addButton(withTitle: "Esquecer")
        alert.addButton(withTitle: "Cancelar")
        if alert.runModal() == .alertFirstButtonReturn {
            forgetDevice(endpoint: dev.endpoint)
            show("Dispositivo \(dev.title) removido.")
        }
    }

    @objc private func openClientSettings() {
        tabs.selectedSegment = 0
        settingsOpen = true
        applyViewVisibility()
    }
    private func refreshChrome() {
        guard uiBuilt else { return }
        sessionModeHint.stringValue = sessionModeControl.selectedSegment == 1
            ? "Latência mín. · 4:2:0 · FPS"
            : "Textos nítidos 4:4:4 · Mouse 0 ms"
        videoSummaryLabel.stringValue = clientVideoSummary()
        let hostLabel = hostPanel.hasPendingRequest ? "● PIN" : (hostPanel.hasMissingPermissions ? "⚠ Host" : (hostPanel.isSharing ? "● Host" : "Host"))
        tabs.setLabel(hostLabel, forSegment: 1)

        let showBanner = hostPanel.hasPendingRequest && tabs.selectedSegment == 0 && !settingsOpen
        hostPinBanner.isHidden = !showBanner
        hostPinBannerLabel.isHidden = !showBanner
        hostPinBannerBtn.isHidden = !showBanner

        if process != nil {
            if stage == "pin" || stage == "compare" {
                statusPill.stringValue = "● Digite o PIN no Host"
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
        } else if !discoveredHosts.isEmpty {
            statusPill.stringValue = "● \(discoveredHosts.count) online"
            statusPill.textColor = ClientTheme.ok
        } else {
            statusPill.stringValue = "● Pronto"
            statusPill.textColor = ClientTheme.dim
        }

        button.bezelColor = (process != nil && stage == "connected") ? .systemRed : ClientTheme.blue
        scanButton.isEnabled = process == nil && !scanning

        let pairing = !comparison.isHidden
        statusCard?.fill = pairing ? ClientTheme.accentSoft : ClientTheme.soft
        statusCard?.border = pairing ? ClientTheme.blue : ClientTheme.line
        status.frame = pairing ? NSMakeRect(194, 58, 366, 56) : NSMakeRect(38, 72, 524, 50)
        detail.isHidden = pairing
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        window.title = "Stream"
        window.isReleasedWhenClosed = false
        guard let root = window.contentView else { return }

        localAddresses = detectLocalAddresses()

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
        brand.frame = NSMakeRect(44, 661, 70, 24)
        brand.font = .systemFont(ofSize: 16, weight: .semibold)
        brand.textColor = ClientTheme.text
        root.addSubview(brand)

        tabs.frame = NSMakeRect(204, 659, 192, 28)
        tabs.selectedSegment = 0
        tabs.target = self
        tabs.action = #selector(switchTab)
        root.addSubview(tabs)

        settingsButton.frame = NSMakeRect(474, 659, 108, 28)
        settingsButton.target = self
        settingsButton.action = #selector(toggleSettings)
        root.addSubview(settingsButton)

        // Banner quando Host recebe pedido de pareamento enquanto Cliente mostra seu próprio PIN
        hostPinBanner.frame = NSMakeRect(20, 544, 560, 38)
        hostPinBanner.isHidden = true
        computersView.addSubview(hostPinBanner)
        hostPinBannerLabel.frame = NSMakeRect(34, 554, 396, 18)
        hostPinBannerLabel.font = .systemFont(ofSize: 12.5, weight: .semibold)
        hostPinBannerLabel.textColor = ClientTheme.blue
        hostPinBannerLabel.isHidden = true
        computersView.addSubview(hostPinBannerLabel)
        hostPinBannerBtn.frame = NSMakeRect(444, 549, 122, 28)
        hostPinBannerBtn.bezelColor = ClientTheme.blue
        hostPinBannerBtn.target = self
        hostPinBannerBtn.action = #selector(jumpToHostPin)
        hostPinBannerBtn.isHidden = true
        computersView.addSubview(hostPinBannerBtn)

        // Tab 0 · Cliente
        let connectCard = ClientSurface(frame: NSMakeRect(20, 164, 560, 260), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        computersView.addSubview(connectCard)

        heading.frame = NSMakeRect(38, 394, 280, 22)
        heading.font = .systemFont(ofSize: 15, weight: .semibold)
        heading.textColor = ClientTheme.text
        computersView.addSubview(heading)

        statusPill.frame = NSMakeRect(360, 395, 202, 18)
        statusPill.alignment = .right
        statusPill.font = .systemFont(ofSize: 12, weight: .semibold)
        statusPill.textColor = ClientTheme.dim
        computersView.addSubview(statusPill)

        ip.frame = NSMakeRect(38, 358, 424, 28)
        ip.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        ip.delegate = self
        ip.placeholderString = "Ex.: 192.168.1.50 ou 100.x.y.z"
        ip.stringValue = defaults.string(forKey: "ip") ?? savedDevices.devices.first?.address ?? ""
        computersView.addSubview(ip)

        scanButton.frame = NSMakeRect(470, 357, 92, 30)
        scanButton.target = self
        scanButton.action = #selector(scanNow)
        computersView.addSubview(scanButton)

        hint.frame = NSMakeRect(38, 334, 524, 18)
        hint.textColor = ClientTheme.dim
        hint.font = .systemFont(ofSize: 12)
        computersView.addSubview(hint)

        useHostPassword.frame = NSMakeRect(38, 304, 300, 22)
        useHostPassword.target = self
        useHostPassword.action = #selector(toggleUseHostPassword)
        computersView.addSubview(useHostPassword)

        hostPasswordField.frame = NSMakeRect(38, 274, 524, 26)
        hostPasswordField.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        hostPasswordField.placeholderString = "Senha permanente cadastrada no Host"
        hostPasswordField.isHidden = true
        computersView.addSubview(hostPasswordField)

        sessionModeControl.frame = NSMakeRect(38, 234, 310, 28)
        sessionModeControl.selectedSegment = 0
        sessionModeControl.target = self
        sessionModeControl.action = #selector(sessionModeChanged)
        computersView.addSubview(sessionModeControl)

        sessionModeHint.frame = NSMakeRect(356, 239, 206, 18)
        sessionModeHint.alignment = .right
        sessionModeHint.font = .systemFont(ofSize: 11)
        sessionModeHint.textColor = ClientTheme.dim
        computersView.addSubview(sessionModeHint)

        fullscreenOption.frame = NSMakeRect(38, 208, 360, 20)
        fullscreenOption.font = .systemFont(ofSize: 11.5)
        fullscreenOption.target = self
        fullscreenOption.action = #selector(toggleFullscreenOption(_:))
        computersView.addSubview(fullscreenOption)

        videoSummaryLabel.frame = NSMakeRect(38, 182, 412, 18)
        videoSummaryLabel.font = .systemFont(ofSize: 11.5)
        videoSummaryLabel.textColor = ClientTheme.dim
        videoSummaryLabel.lineBreakMode = .byTruncatingTail
        computersView.addSubview(videoSummaryLabel)

        adjustVideoButton.frame = NSMakeRect(458, 178, 104, 26)
        adjustVideoButton.controlSize = .small
        adjustVideoButton.target = self
        adjustVideoButton.action = #selector(openClientSettings)
        computersView.addSubview(adjustVideoButton)

        // Meus dispositivos salvos
        let savedCard = ClientSurface(frame: NSMakeRect(20, 432, 560, 106), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        computersView.addSubview(savedCard)

        let savedHeading = NSTextField(labelWithString: "Meus Computadores")
        savedHeading.frame = NSMakeRect(38, 512, 280, 20)
        savedHeading.font = .systemFont(ofSize: 14, weight: .semibold)
        savedHeading.textColor = ClientTheme.text
        computersView.addSubview(savedHeading)

        savedCountLabel.frame = NSMakeRect(400, 513, 162, 18)
        savedCountLabel.alignment = .right
        savedCountLabel.font = .systemFont(ofSize: 11.5, weight: .semibold)
        savedCountLabel.textColor = ClientTheme.dim
        computersView.addSubview(savedCountLabel)

        savedScroll.frame = NSMakeRect(36, 438, 528, 68)
        savedScroll.drawsBackground = false
        savedScroll.hasVerticalScroller = true
        savedScroll.autohidesScrollers = true
        savedScroll.borderType = .noBorder
        savedScroll.documentView = savedListContainer
        computersView.addSubview(savedScroll)

        // Status / PIN card
        let sCard = ClientSurface(frame: NSMakeRect(20, 16, 560, 140), fill: ClientTheme.soft, border: ClientTheme.line, radius: 9)
        statusCard = sCard
        computersView.addSubview(sCard)

        comparison.frame = NSMakeRect(38, 66, 150, 44)
        comparison.font = .monospacedDigitSystemFont(ofSize: 32, weight: .semibold)
        comparison.textColor = ClientTheme.blue
        comparison.isHidden = true
        computersView.addSubview(comparison)

        status.frame = NSMakeRect(38, 72, 524, 50)
        status.font = .systemFont(ofSize: 12.5, weight: .medium)
        computersView.addSubview(status)

        detail.frame = NSMakeRect(38, 28, 524, 38)
        detail.font = .systemFont(ofSize: 11.5)
        detail.textColor = ClientTheme.dim
        computersView.addSubview(detail)

        root.addSubview(computersView)

        // Tab 1 · Host
        hostPanel.embed(in: hostView, ownerWindow: window)
        hostPanel.onStatusChanged = { [weak self] in self?.refreshChrome() }
        hostPanel.onOpenRequested = { [weak self] in
            guard let self else { return }
            self.tabs.selectedSegment = 1
            self.settingsOpen = false
            self.applyViewVisibility()
        }
        hostPanel.onPinRequest = { [weak self] in
            guard let self else { return }
            if self.comparison.isHidden {
                self.tabs.selectedSegment = 1
                self.settingsOpen = false
                self.applyViewVisibility()
                self.hostPanel.focusPinField()
            } else {
                self.refreshChrome()
            }
        }
        hostView.isHidden = true
        root.addSubview(hostView)

        // Configurações do Cliente (modelo Artemis: Cliente escolhe vídeo, áudio e controles)
        ensureClientPopupsPopulated()
        let prefHeading = NSTextField(labelWithString: "Configurações do Cliente")
        prefHeading.frame = NSMakeRect(22, 558, 556, 22)
        prefHeading.font = .systemFont(ofSize: 16, weight: .semibold)
        prefHeading.textColor = ClientTheme.text
        preferencesView.addSubview(prefHeading)

        let prefSub = NSTextField(labelWithString: "Resolução, FPS, bitrate e codec são negociados automaticamente com qualquer Host.")
        prefSub.frame = NSMakeRect(22, 538, 556, 16)
        prefSub.font = .systemFont(ofSize: 11.5)
        prefSub.textColor = ClientTheme.dim
        preferencesView.addSubview(prefSub)

        let prefCardA = ClientSurface(frame: NSMakeRect(20, 336, 560, 194), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        preferencesView.addSubview(prefCardA)

        let prefTitleA = NSTextField(labelWithString: "Vídeo e Performance")
        prefTitleA.frame = NSMakeRect(38, 502, 210, 18)
        prefTitleA.font = .systemFont(ofSize: 13, weight: .semibold)
        prefTitleA.textColor = ClientTheme.text
        preferencesView.addSubview(prefTitleA)

        fullscreenPrefOption.frame = NSMakeRect(272, 500, 128, 22)
        fullscreenPrefOption.toolTip = "Inicia o vídeo em tela cheia (atalho: Ctrl+Alt+Shift+X)."
        fullscreenPrefOption.target = self
        fullscreenPrefOption.action = #selector(toggleFullscreenOption(_:))
        preferencesView.addSubview(fullscreenPrefOption)

        overlayOption.frame = NSMakeRect(408, 500, 154, 22)
        overlayOption.target = self
        overlayOption.action = #selector(optionChanged)
        preferencesView.addSubview(overlayOption)

        let resLbl = NSTextField(labelWithString: "Resolução:")
        resLbl.frame = NSMakeRect(38, 466, 74, 18); resLbl.font = .systemFont(ofSize: 11.5); resLbl.textColor = ClientTheme.dim
        preferencesView.addSubview(resLbl)
        resolutionPopup.frame = NSMakeRect(112, 460, 176, 26)
        resolutionPopup.target = self; resolutionPopup.action = #selector(optionChanged)
        preferencesView.addSubview(resolutionPopup)

        let fpsLbl = NSTextField(labelWithString: "FPS:")
        fpsLbl.frame = NSMakeRect(302, 466, 36, 18); fpsLbl.font = .systemFont(ofSize: 11.5); fpsLbl.textColor = ClientTheme.dim
        preferencesView.addSubview(fpsLbl)
        fpsPopup.frame = NSMakeRect(338, 460, 224, 26)
        fpsPopup.target = self; fpsPopup.action = #selector(optionChanged)
        preferencesView.addSubview(fpsPopup)

        let brLbl = NSTextField(labelWithString: "Bitrate:")
        brLbl.frame = NSMakeRect(38, 428, 74, 18); brLbl.font = .systemFont(ofSize: 11.5); brLbl.textColor = ClientTheme.dim
        preferencesView.addSubview(brLbl)
        bitratePopup.frame = NSMakeRect(112, 422, 176, 26)
        bitratePopup.target = self; bitratePopup.action = #selector(optionChanged)
        preferencesView.addSubview(bitratePopup)

        let codecLbl = NSTextField(labelWithString: "Codec:")
        codecLbl.frame = NSMakeRect(302, 428, 48, 18); codecLbl.font = .systemFont(ofSize: 11.5); codecLbl.textColor = ClientTheme.dim
        preferencesView.addSubview(codecLbl)
        codecPopup.frame = NSMakeRect(352, 422, 210, 26)
        codecPopup.target = self; codecPopup.action = #selector(optionChanged)
        preferencesView.addSubview(codecPopup)

        hdrOption.frame = NSMakeRect(38, 384, 220, 22)
        hdrOption.target = self; hdrOption.action = #selector(optionChanged)
        preferencesView.addSubview(hdrOption)

        matchDisplayOption.frame = NSMakeRect(280, 384, 282, 22)
        matchDisplayOption.target = self; matchDisplayOption.action = #selector(optionChanged)
        preferencesView.addSubview(matchDisplayOption)

        yuv444Option.frame = NSMakeRect(38, 350, 190, 22)
        yuv444Option.toolTip = "Usa YUV 4:4:4 real via NVENC/Metal para máxima nitidez em texto (H.264/HEVC)."
        yuv444Option.target = self; yuv444Option.action = #selector(optionChanged)
        preferencesView.addSubview(yuv444Option)

        vsyncOption.frame = NSMakeRect(234, 350, 165, 22)
        vsyncOption.target = self; vsyncOption.action = #selector(optionChanged)
        preferencesView.addSubview(vsyncOption)

        audioFecOption.frame = NSMakeRect(404, 350, 164, 22)
        audioFecOption.target = self; audioFecOption.action = #selector(optionChanged)
        preferencesView.addSubview(audioFecOption)

        let prefCardB = ClientSurface(frame: NSMakeRect(20, 214, 560, 114), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        preferencesView.addSubview(prefCardB)

        let prefTitleB = NSTextField(labelWithString: "Áudio, entrada e controles")
        prefTitleB.frame = NSMakeRect(38, 302, 260, 18)
        prefTitleB.font = .systemFont(ofSize: 13, weight: .semibold)
        prefTitleB.textColor = ClientTheme.text
        preferencesView.addSubview(prefTitleB)

        options[0].frame = NSMakeRect(38, 272, 240, 22)
        options[0].target = self; options[0].action = #selector(optionChanged)
        preferencesView.addSubview(options[0])

        mouseModePopup.frame = NSMakeRect(302, 268, 260, 26)
        mouseModePopup.target = self; mouseModePopup.action = #selector(optionChanged)
        preferencesView.addSubview(mouseModePopup)

        options[5].frame = NSMakeRect(38, 244, 210, 22)
        options[5].target = self; options[5].action = #selector(optionChanged)
        preferencesView.addSubview(options[5])

        options[6].frame = NSMakeRect(256, 244, 120, 22)
        options[6].target = self; options[6].action = #selector(optionChanged)
        preferencesView.addSubview(options[6])

        options[4].frame = NSMakeRect(38, 220, 524, 22)
        options[4].toolTip = "Recusa a conexão se o Host estiver usando a tela principal padrão."
        options[4].target = self; options[4].action = #selector(optionChanged)
        preferencesView.addSubview(options[4])

        let prefCardExtras = ClientSurface(frame: NSMakeRect(20, 114, 560, 92), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        preferencesView.addSubview(prefCardExtras)

        let prefTitleExtras = NSTextField(labelWithString: "Microfone, câmeras e texto")
        prefTitleExtras.frame = NSMakeRect(38, 180, 340, 18)
        prefTitleExtras.font = .systemFont(ofSize: 13, weight: .semibold)
        prefTitleExtras.textColor = ClientTheme.text
        preferencesView.addSubview(prefTitleExtras)

        let extraCoords: [(Int, CGFloat, CGFloat, CGFloat)] = [
            (1, 38, 150, 240), (2, 294, 150, 268),
            (3, 38, 122, 240), (7, 294, 122, 268)
        ]
        for (idx, x, y, w) in extraCoords {
            let opt = options[idx]
            opt.frame = NSMakeRect(x, y, w, 22)
            opt.target = self; opt.action = #selector(authorize)
            preferencesView.addSubview(opt)
        }

        let prefCardC = ClientSurface(frame: NSMakeRect(20, 10, 560, 96), fill: ClientTheme.card, border: ClientTheme.line, radius: 9)
        preferencesView.addSubview(prefCardC)

        let prefTitleC = NSTextField(labelWithString: "Avançado (legado)")
        prefTitleC.frame = NSMakeRect(38, 80, 300, 18)
        prefTitleC.font = .systemFont(ofSize: 13, weight: .semibold)
        prefTitleC.textColor = ClientTheme.text
        preferencesView.addSubview(prefTitleC)

        manual.frame = NSMakeRect(38, 52, 200, 22)
        manual.target = self
        manual.action = #selector(selectManual)
        preferencesView.addSubview(manual)

        guest.frame = NSMakeRect(256, 52, 260, 22)
        guest.target = self
        guest.action = #selector(selectGuest)
        preferencesView.addSubview(guest)

        token.frame = NSMakeRect(38, 20, 524, 26)
        token.font = .monospacedSystemFont(ofSize: 12.5, weight: .regular)
        token.isHidden = true
        token.delegate = self
        token.placeholderString = "Código de convite ou senha legada"
        preferencesView.addSubview(token)

        preferencesView.isHidden = true
        root.addSubview(preferencesView)

        // Barra inferior fixa (Diagnóstico + Conectar)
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

        loadPersistedClientSettings()
        uiBuilt = true
        syncComboBox()
        rebuildSavedList()
        Timer.scheduledTimer(withTimeInterval: 0.35, repeats: true) { [weak self] _ in self?.pollText() }
        changeMode()

        // Host sempre ativo automaticamente ao abrir o app (modelo Artemis/Apollo).
        hostPanel.prepare()
        hostPanel.startListeningIfIdle()

        scan()
        Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in self?.scan() }
        window.initialFirstResponder = ip
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    @objc func selectManual() {
        unsaved = false
        if manual.state == .on {
            guest.state = .off
            useHostPassword.state = .off
            hostPasswordField.isHidden = true
        }
        changeMode()
    }
    @objc func selectGuest() {
        unsaved = false
        if guest.state == .on {
            manual.state = .off
            useHostPassword.state = .off
            hostPasswordField.isHidden = true
        }
        changeMode()
    }
    @objc func changeMode() {
        clearRetry()
        if !unsaved { token.stringValue = "" }
        token.placeholderString = guest.state == .on ? "Senha legada de visualização" : "Convite ou deixe em branco se já salvou"
        token.isHidden = manual.state == .off && guest.state == .off
        if guest.state == .on {
            detail.stringValue = "A senha legada permite somente visualização. O aparelho não será registrado."
            show("Informe o IP e a senha legada de visualização.")
        } else if manual.state == .on {
            detail.stringValue = "Convite manual legado."
            show("Use o código do agente ou o pareamento já salvo para este IP.")
        } else {
            detail.stringValue = "Dica: na primeira vez, um PIN de 4 dígitos aparece aqui para digitar no Host (ou use a senha permanente)."
            show("Informe o IP do Host e clique em Conectar.")
        }
        refreshChrome()
    }

    func scan() {
        guard process == nil, !scanning else { return }
        scanning = true
        let p = Process(), output = Pipe()
        p.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
        p.arguments = ["nearby-info"]
        p.standardOutput = output
        do { try p.run() } catch {
            scanning = false
            hint.stringValue = "Busca indisponível. Digite o IP do Host."
            return
        }
        DispatchQueue.global().async {
            let data = output.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            let lines = String(decoding: data, as: UTF8.self).split(separator: "\n").map(String.init)
            DispatchQueue.main.async {
                self.scanning = false
                guard self.process == nil else { return }
                var hosts = [String]()
                for line in lines {
                    let cols = line.split(separator: "\t", maxSplits: 2)
                    guard let ipRaw = cols.first else { continue }
                    let hostIP = String(ipRaw).trimmingCharacters(in: .whitespacesAndNewlines)
                    if self.localAddresses.contains(hostIP) { continue }
                    hosts.append(hostIP)
                    if cols.count > 1 {
                        self.discoveredNames[hostIP] = String(cols[1])
                    }
                    if cols.count > 2 {
                        self.discoveredHasPassword[hostIP] = cols[2] == "1"
                    }
                }
                self.discoveredHosts = hosts
                self.syncComboBox()
                self.rebuildSavedList()
                if hosts.isEmpty {
                    self.hint.stringValue = self.savedDevices.devices.isEmpty
                        ? "Buscando hosts… Você também pode digitar o IP manualmente."
                        : "Use um computador salvo acima ou digite um IP."
                } else {
                    let first = hosts[0]
                    let name = self.discoveredNames[first] ?? first
                    let pwNote = (self.discoveredHasPassword[first] == true) ? " · senha disponível" : ""
                    self.hint.stringValue = "Encontrado: \(name) (\(first))\(pwNote)"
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

    func sessionEnvironment() -> [String: String] {
        ensureClientPopupsPopulated()
        func selected(_ index: Int) -> Bool {
            guard options[index].state == .on else { return false }
            if guest.state == .on { return index == 0 }
            if !token.isHidden { return index <= 1 }
            return true
        }
        let rIdx = max(0, min(Self.resolutionOptions.count - 1, resolutionPopup.indexOfSelectedItem))
        let fIdx = max(0, min(Self.fpsOptions.count - 1, fpsPopup.indexOfSelectedItem))
        let bIdx = max(0, min(Self.bitrateOptions.count - 1, bitratePopup.indexOfSelectedItem))
        let cIdx = max(0, min(Self.codecOptions.count - 1, codecPopup.indexOfSelectedItem))
        let mIdx = max(0, min(Self.mouseModeOptions.count - 1, mouseModePopup.indexOfSelectedItem))
        let res = Self.resolutionOptions[rIdx]
        let codecKey = Self.codecOptions[cIdx].key
        let hevcSupported = VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)
        var acceptList = ["h264"]
        if codecKey != "h264" && hevcSupported {
            acceptList.append("hevc")
            if hdrOption.state == .on { acceptList.append("10bit") }
        }
        if codecKey == "av1" {
            acceptList.append("av1")
        }
        var env: [String: String] = [
            "PATH": "/opt/homebrew/bin:/usr/bin:/bin", "STREAM_NATIVE": "1",
            "STREAM_ACCEPT": acceptList.joined(separator: ","),
            "STREAM_PAD": "0",
            "STREAM_VIRTUAL_PAD": selected(5) ? "1" : "0",
            "STREAM_RUMBLE": selected(6) ? "1" : "0",
            "STREAM_MOUSE": guest.state == .on ? "off" : Self.mouseModeOptions[mIdx].key,
            "STREAM_LISTEN": selected(0) ? "1" : "0",
            "STREAM_MIC": selected(1) ? "1" : "0",
            "STREAM_NEARBY_EXTRAS": token.isHidden ? "1" : "0",
            "STREAM_CLIPBOARD": selected(2) ? "1" : "0",
            "STREAM_CAMERA_APPS": selected(7) ? "1" : "0",
            "STREAM_PREVIEW": selected(3) ? "1" : "0",
            "STREAM_SELECTED_SCREEN": selected(4) ? "1" : "0",
            "STREAM_OVERLAY": overlayOption.state == .on ? "1" : "0",
            "STREAM_VSYNC": vsyncOption.state == .on ? "1" : "0",
            "STREAM_FULLSCREEN": fullscreenOption.state == .on ? "1" : "0",
            "STREAM_SESSION_MODE": sessionModeControl.selectedSegment == 1 ? "game" : "desktop"
        ]
        if token.isHidden && guest.state == .off {
            env["STREAM_CLIENT_PROFILE"] = "1"
            env["STREAM_CLIENT_WIDTH"] = String(res.w)
            env["STREAM_CLIENT_HEIGHT"] = String(res.h)
            env["STREAM_CLIENT_FPS"] = String(Self.fpsOptions[fIdx].value)
            env["STREAM_CLIENT_KBPS"] = String(Self.bitrateOptions[bIdx].kbps)
            env["STREAM_CLIENT_CODEC"] = codecKey
            env["STREAM_CLIENT_HDR"] = hdrOption.state == .on ? "1" : "0"
            env["STREAM_CLIENT_ADAPT"] = Self.bitrateOptions[bIdx].kbps == 0 ? "1" : "0"
            env["STREAM_CLIENT_MATCH_DISPLAY"] = matchDisplayOption.state == .on ? "1" : "0"
            env["STREAM_CLIENT_YUV444"] = yuv444Option.state == .on ? "1" : "0"
            env["STREAM_CLIENT_GAME_MODE"] = sessionModeControl.selectedSegment == 1 ? "1" : "0"
            env["STREAM_CLIENT_AUDIO_FEC"] = audioFecOption.state == .on ? "1" : "0"
        }
        return env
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
        let host = ip.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let destination = StreamAddress(host), !token.isHidden || destination.isLocal else {
            show("Use IPv4 ou IPv6 local sem a porta, como 192.168.1.10 ou fd12::10.", error: true)
            ip.selectText(nil)
            return
        }
        var firstLine = ""
        if useHostPassword.state == .on {
            let pw = hostPasswordField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard (4...128).contains(pw.utf8.count), !pw.utf8.contains(where: { $0 < 32 || $0 == 127 }) else {
                show("Digite a senha permanente do host (4 a 128 caracteres).", error: true)
                hostPasswordField.selectText(nil)
                return
            }
            firstLine = pw
        } else if !token.isHidden {
            guard let code = AccessForm.code(token.stringValue, guest: guest.state == .on) else {
                show(guest.state == .on ? AccessForm.passwordHint : "Confira o convite.", error: true)
                token.selectText(nil)
                return
            }
            firstLine = code
        }

        let p = Process(), input = Pipe(), output = Pipe(), errPipe = Pipe()
        p.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
        p.arguments = launchArguments(endpoint: destination.endpoint, record: destination.record)
        p.environment = ProcessInfo.processInfo.environment.merging(sessionEnvironment()) { _, new in new }
        p.standardInput = input
        p.standardOutput = output
        p.standardError = errPipe
        do { try p.run() } catch {
            show("Falha ao iniciar o cliente. " + error.localizedDescription, error: true)
            return
        }
        savePersistedClientSettings()
        clearRetry()
        peerCertificate = nil
        process = p
        notes.removeAll()
        detail.stringValue = ""
        lastErrorLine = ""
        rebuildSavedList()
        let nearby = token.isHidden
        nearbyEndpoint = nearby ? destination.endpoint : nil
        if nearby { pipe = input.fileHandleForWriting }
        stage = ""
        unsaved = false
        ip.stringValue = host
        ip.isEnabled = false
        hostPasswordField.isEnabled = false
        useHostPassword.isEnabled = false
        button.title = "Cancelar"
        button.keyEquivalent = ""
        show("Conectando a \(host)…")
        let initialData = Data((firstLine + "\n").utf8)
        let shouldSendInitial = !token.isHidden || useHostPassword.state == .on
        if guest.state == .on { token.stringValue = "" }
        if useHostPassword.state == .on { hostPasswordField.stringValue = "" }
        let errGroup = DispatchGroup()
        errGroup.enter()
        DispatchQueue.global().async {
            defer { errGroup.leave() }
            var errBuffer = Data()
            while true {
                let chunk = errPipe.fileHandleForReading.availableData
                if chunk.isEmpty { break }
                errBuffer.append(chunk)
                while let end = errBuffer.firstIndex(of: 10) {
                    let line = String(decoding: errBuffer[..<end], as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                    errBuffer.removeSubrange(...end)
                    if !line.isEmpty && !line.contains("Stats {") {
                        let clipped = String(line.prefix(160))
                        DispatchQueue.main.async {
                            if clipped.hasPrefix("Error:") || self.lastErrorLine.isEmpty || !self.lastErrorLine.hasPrefix("Error:") {
                                self.lastErrorLine = clipped
                            }
                        }
                    }
                }
            }
            let tail = String(decoding: errBuffer, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            if !tail.isEmpty && !tail.contains("Stats {") {
                let clipped = String(tail.prefix(160))
                DispatchQueue.main.async {
                    if clipped.hasPrefix("Error:") || self.lastErrorLine.isEmpty || !self.lastErrorLine.hasPrefix("Error:") {
                        self.lastErrorLine = clipped
                    }
                }
            }
        }
        DispatchQueue.global().async {
            if shouldSendInitial {
                try? input.fileHandleForWriting.write(contentsOf: initialData)
            }
            if !nearby { input.fileHandleForWriting.closeFile() }
            var buffer = Data()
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
            errGroup.wait()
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
        if event.hasPrefix("pin ") {
            let pin = String(event.dropFirst(4))
            stage = "pin"
            show("Digite este PIN no aplicativo do Host para conectar.")
            comparison.stringValue = Self.formatPIN(pin)
            comparison.isHidden = false
            refreshChrome()
            return
        }
        if event.hasPrefix("compare ") {
            stage = "compare"
            show("Compare os números e confirme no computador.")
            comparison.stringValue = String(event.dropFirst(8))
            comparison.isHidden = false
            refreshChrome()
            return
        }
        switch event {
        case "room-observer": show("Sala · observando, sem controle"); return
        case "room-control": show("Sala · controle concedido pelo computador"); return
        case "mouse-only": note("Visualização ou mouse limitado pelo host."); return
        case "desktop": note("Controle completo • Ctrl+Alt+Shift+Q para sair"); return
        case "paired":
            comparison.isHidden = true
            show("Pareado! Abrindo sessão…")
        case "revoked": show("Acesso revogado no host. Iniciando novo pareamento…")
        case "pin-wrong": show("PIN incorreto. Tente novamente.", error: true)
        case "pin-denied": show("Pedido recusado no Host.", error: true)
        case "password-wrong": show("Senha permanente incorreta.", error: true)
        case "password-disabled": show("Este host não tem senha permanente configurada. Conecte usando PIN.", error: true)
        case "negotiating": show("Verificando recursos do host…")
        case "looking": show("Procurando o host…")
        case "retry-refused": show("O pareamento anterior não está disponível.")
        case "trusted": show("Dispositivo já pareado. Conectando…")
        case "saving": show("Salvando o acesso nas Chaves…")
        case "vault": show("Buscando o pareamento salvo…")
        case "code": show("Verificando credencial…")
        case "connecting": show("Conectando a \(ip.stringValue) na porta 4343…")
        case "auth": show("Host encontrado. Autenticando…")
        case "authenticated":
            defaults.set(ip.stringValue, forKey: "ip")
            show("Pareamento aceito. Iniciando áudio e vídeo…")
        case "unsaved": unsaved = true; return
        case "connected":
            button.title = "Desconectar"
            comparison.isHidden = true
            if !unsaved { token.stringValue = "" }
            if guest.state == .off && !unsaved {
                let fp = token.isHidden ? peerCertificate : nil
                let manualRec = token.isHidden ? nil : StreamAddress(ip.stringValue)?.record
                if let saved = savedDevices.remember(address: ip.stringValue, fingerprint: fp, manualRecord: manualRec),
                   saved.name.isEmpty, let knownName = discoveredNames[ip.stringValue] {
                    savedDevices.rename(endpoint: saved.endpoint, name: knownName)
                }
                syncComboBox()
                rebuildSavedList()
            }
            show("Conectado a \(ip.stringValue).")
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
        process = nil
        ip.isEnabled = true
        hostPasswordField.isEnabled = true
        useHostPassword.isEnabled = true
        button.isEnabled = true
        button.title = "Conectar"
        button.keyEquivalent = "\r"
        comparison.isHidden = true
        rebuildSavedList()
        if stage == "cancelled" { show("Conexão encerrada."); return }
        if success { show("Sessão encerrada."); return }
        if stage == "connected", !unsaved, token.isHidden, let failedEndpoint, let certificate,
           StreamAddress(ip.stringValue)?.endpoint == failedEndpoint {
            retry = (failedEndpoint, certificate, options[4].state == .on)
            button.title = "Reconectar"
            show("Sessão interrompida em \(ip.stringValue). Clique em Reconectar.", error: true)
            return
        }
        let message: String
        switch stage {
        case "pin-wrong": message = "PIN incorreto. Clique em Conectar para tentar novamente."
        case "pin-denied": message = "Pedido recusado no Host."
        case "password-wrong": message = "Senha permanente incorreta."
        case "password-disabled": message = "Este host não tem senha permanente cadastrada. Desmarque a opção para parear com PIN."
        case "looking": message = "Não encontrei o Host. Verifique se o aplicativo está aberto no outro computador e o IP está correto."
        case "connecting": message = "Sem resposta de \(ip.stringValue). Confira o IP e a rede."
        case "certificate": message = "O certificado do host mudou. Tente conectar novamente."
        case "auth": message = "Falha na autenticação. Confira as permissões no Host."
        case "authenticated": message = "Pareamento aceito, mas não foi possível iniciar a captura ou o player. Confira as permissões no Host."
        case "negotiating":
            message = options[4].state == .on
                ? "O Host está usando a tela padrão. Desmarque \"Exigir monitor específico no host\" em ⚙ Config."
                : "O Host recusou os recursos extras solicitados na negociação."
        default: message = "A conexão não pôde ser concluída."
        }
        if detail.stringValue.isEmpty && !lastErrorLine.isEmpty {
            detail.stringValue = lastErrorLine
        }
        show(message, error: true)
    }
}

let client = Client()
#if CLIENT_TEST
ClientTest.run(client)
#else
app.delegate = client
app.run()
#endif
