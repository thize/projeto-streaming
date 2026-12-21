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

struct HostProbeState: Codable, Equatable {
    let endpoint: String
    let online: Bool
    let busy: Bool
    let name: String
    let has_password: Bool
    let virtual_display: Bool
    let rtt_ms: Int?
}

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
    static let canvas = dynamic(0xe9edf2, 0x10151c)
    static let card = dynamic(0xffffff, 0x19202a)
    static let soft = dynamic(0xf3f6fa, 0x222b37)
    static let accentSoft = dynamic(0xecf4ff, 0x1c2f47)
    static let okSoft = dynamic(0xe8f8f0, 0x173126)
    static let warnSoft = dynamic(0xfff5e0, 0x342814)
    static let errSoft = dynamic(0xfdecec, 0x3a1c1e)
    static let line = dynamic(0xd6dce4, 0x313c49)
    static let text = dynamic(0x1b232d, 0xedf3fb)
    static let dim = dynamic(0x5b6776, 0x9fb0c4)
    static let blue = dynamic(0x0965c9, 0x2e82e8)
    static let ok = dynamic(0x147047, 0x67e5a8)
    static let warn = dynamic(0x9a5b00, 0xf6c453)
    static let danger = dynamic(0xbb2525, 0xff8f8f)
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

private final class FlippedDocumentView: NSView {
    override var isFlipped: Bool { true }
}

class Client: NSObject, NSApplicationDelegate, NSComboBoxDelegate, NSTextFieldDelegate {
    private static let winW: CGFloat = 640
    private static let winH: CGFloat = 740
    private static let topBarH: CGFloat = 54
    private static let contentW: CGFloat = 592

    var nearbyEndpoint: String?
    private var activeEndpoint: String?
    private var peerCertificate: String?
    private(set) var retry: (endpoint: String, certificate: String, requireScreen: Bool)?
    var retryEndpoint: String? { retry?.endpoint }
    var defaults = UserDefaults.standard
    private var localAddresses: Set<String> = []
    var discoveredNames: [String: String] = [:]
    var discoveredHasPassword: [String: Bool] = [:]
    var discoveredViaTailscale: [String: Bool] = [:]
    var deviceStatuses: [String: HostProbeState] = [:]
    private var probing = false
    private var initialProbeDone = false

    private(set) var clientNativeDisplay: (w: Int, h: Int, hz: Int)?
    private(set) var clientSafeAreaDisplay: (w: Int, h: Int)?
    private(set) var resolutionOptions: [ResolutionOption] = []
    private(set) var fpsOptions: [(title: String, value: Int)] = []

    static let bitratePresets = [0, 500, 1000, 4000, 8000, 12000, 20000, 35000, 50000, 80000, 100000, 150000, 250000, 500000]
    static let codecOptions: [(title: String, key: String)] = [
        ("Automático (Recomendado)", "auto"),
        ("H.264 (Compatibilidade)", "h264"),
        ("HEVC / H.265 (Nitidez)", "hevc"),
        ("AV1 (Experimental)", "av1")
    ]
    static let displayTargetOptions: [(title: String, key: String)] = [
        ("Monitor do Host", "host"),
        ("Ajustar monitor", "host_match"),
        ("Monitor Virtual", "virtual")
    ]
    static let audioChannelOptions: [(title: String, key: String)] = [
        ("Estéreo (2.0)", "stereo"),
        ("5.1 Surround", "5.1")
    ]
    static let webcamModeOptions: [(title: String, key: String)] = [
        ("Desativada", "off"),
        ("Apps (OBS Virtual Camera · 640×360)", "obs"),
        ("Prévia na janela do Host (160×90)", "preview")
    ]
    static let shortcutCaptureOptions: [(title: String, key: String)] = [
        ("Nunca", "never"),
        ("Tela cheia", "fullscreen"),
        ("Sempre", "always")
    ]
    var accessibilityGranted: () -> Bool = { AXIsProcessTrusted() }

    let window = NSWindow(
        contentRect: NSMakeRect(0, 0, 640, 740),
        styleMask: [.titled, .closable, .miniaturizable],
        backing: .buffered,
        defer: false
    )
    let hostPanel = HostPanel()
    let diagnostics = Diagnostics()
    var savedDevices = SavedDeviceStore()
    var discoveredHosts = [String]()
    @objc func share() { hostPanel.open() }

    // Navigation
    private let tabs = NSSegmentedControl(labels: ["Cliente", "Host"], trackingMode: .selectOne, target: nil, action: nil)
    private let settingsButton = NSButton(title: "⚙ Config.", target: nil, action: nil)
    private let settingsScopeTabs = NSSegmentedControl(labels: ["🖥 Cliente", "📡 Host"], trackingMode: .selectOne, target: nil, action: nil)
    private(set) var settingsOpen = false
    private(set) var settingsTab = 0 // 0 = Cliente, 1 = Host

    // Root views
    private let clientScroll = NSScrollView(frame: NSMakeRect(0, 0, 640, 686))
    private let clientDoc = FlippedDocumentView(frame: NSMakeRect(0, 0, 624, 686))
    private let hostView = NSView(frame: NSMakeRect(0, 0, 640, 686))
    private let settingsContainer = NSView(frame: NSMakeRect(0, 0, 640, 686))
    private let settingsScroll = NSScrollView(frame: NSMakeRect(0, 0, 640, 634))
    private let clientSettingsDoc = FlippedDocumentView(frame: NSMakeRect(0, 0, 624, 700))
    private let hostSettingsDoc = NSView(frame: NSMakeRect(0, 0, 624, 520))

    // Client controls
    let ip = NSComboBox(frame: .zero)
    let useHostPassword = NSButton(checkboxWithTitle: "Usar senha permanente do host", target: nil, action: nil)
    let hostPasswordField = NSSecureTextField(frame: .zero)
    let manualConnectButton = NSButton(title: "Conectar", target: nil, action: nil)
    let scanButton = NSButton(title: "↻ Atualizar", target: nil, action: nil)
    let comparison = NSTextField(labelWithString: "")
    let status = NSTextField(wrappingLabelWithString: "")
    let detail = NSTextField(wrappingLabelWithString: "")
    let sessionActionButton = NSButton(title: "Cancelar", target: nil, action: nil)
    private let sessionStatusBanner = ClientSurface(frame: .zero, fill: ClientTheme.soft, border: ClientTheme.line, radius: 10)
    private let hostPinBanner = ClientSurface(frame: .zero, fill: ClientTheme.accentSoft, border: ClientTheme.blue, radius: 10)
    private let hostPinBannerLabel = NSTextField(labelWithString: "Pedido de pareamento recebido no Host.")
    private let hostPinBannerBtn = NSButton(title: "Digitar PIN →", target: nil, action: nil)

    // Mode & summary strip
    let sessionModeControl = NSSegmentedControl(labels: ["🖥 Trabalho / Desktop", "🎮 Jogos"], trackingMode: .selectOne, target: nil, action: nil)
    private let videoSummaryLabel = NSTextField(labelWithString: "")
    private let adjustVideoButton = NSButton(title: "Ajustar ⚙", target: nil, action: nil)

    // Settings → Cliente controls
    let displayTargetControl = NSSegmentedControl(labels: ["Monitor do Host", "Ajustar monitor", "Monitor Virtual"], trackingMode: .selectOne, target: nil, action: nil)
    private let displayTargetHint = NSTextField(labelWithString: "")
    let resolutionPopup = NSPopUpButton()
    private let customResRow = NSView(frame: .zero)
    let customWidthField = NSTextField(frame: .zero)
    let customHeightField = NSTextField(frame: .zero)
    private let customAspectLabel = NSTextField(labelWithString: "→ 16:9")
    let scaleSlider = NSSlider(value: 100, minValue: 50, maxValue: 200, target: nil, action: nil)
    private let scaleValueLabel = NSTextField(labelWithString: "100%")
    let fpsPopup = NSPopUpButton()
    let customFpsField = NSTextField(frame: .zero)
    let windowModeControl = NSSegmentedControl(labels: ["Janela", "Tela cheia sem bordas"], trackingMode: .selectOne, target: nil, action: nil)

    let autoBitrateOption = NSButton(checkboxWithTitle: "Automático", target: nil, action: nil)
    let bitrateSlider = NSSlider(value: 20, minValue: 0.5, maxValue: 500, target: nil, action: nil)
    private let bitrateValueLabel = NSTextField(labelWithString: "Auto (20 Mbps)")
    private let bitrateResetButton = NSButton(title: "Usar padrão", target: nil, action: nil)
    let codecPopup = NSPopUpButton()
    let yuv444Option = NSButton(checkboxWithTitle: "Texto nítido (YUV 4:4:4)", target: nil, action: nil)
    let hdrOption = NSButton(checkboxWithTitle: "HDR / 10 bits", target: nil, action: nil)
    let vsyncOption = NSButton(checkboxWithTitle: "V-Sync (evita tearing)", target: nil, action: nil)
    let framePacingOption = NSButton(checkboxWithTitle: "Suavização de quadros (Frame Pacing)", target: nil, action: nil)
    let overlayOption = NSButton(checkboxWithTitle: "Overlay de estatísticas (Ctrl+Alt+Shift+O)", target: nil, action: nil)

    let audioOption = NSButton(checkboxWithTitle: "Ouvir som do computador", target: nil, action: nil)
    let audioChannelsPopup = NSPopUpButton()
    let audioFecOption = NSButton(checkboxWithTitle: "Proteção de áudio (Opus FEC)", target: nil, action: nil)
    let micOption = NSButton(checkboxWithTitle: "Enviar microfone (F8)", target: nil, action: nil)
    let mouseModeControl = NSSegmentedControl(labels: ["Cursor normal (Desktop)", "Mouse de jogo (Relativo)"], trackingMode: .selectOne, target: nil, action: nil)
    private let mouseModeHint = NSTextField(labelWithString: "Alterne durante a sessão com Ctrl+Alt+Shift+M.")
    let shortcutCaptureControl = NSSegmentedControl(labels: ["Nunca", "Tela cheia", "Sempre"], trackingMode: .selectOne, target: nil, action: nil)
    private let shortcutCaptureHint = NSTextField(wrappingLabelWithString: "")
    private let shortcutAccessButton = NSButton(title: "Acessibilidade →", target: nil, action: nil)
    let gamepadsOption = NSButton(checkboxWithTitle: "Controles Xbox (até 4)", target: nil, action: nil)
    let rumbleOption = NSButton(checkboxWithTitle: "Vibração", target: nil, action: nil)
    let clipboardOption = NSButton(checkboxWithTitle: "Clipboard (texto, imagens, arquivos)", target: nil, action: nil)
    let webcamPopup = NSPopUpButton()
    private let benchmarkButton = NSButton(title: "Abrir Benchmark visual", target: nil, action: nil)

    // Runtime state
    private var awaitingPermission = false
    private var uiBuilt = false
    var scanning = false
    var process: Process?
    var stage = ""
    private var lastErrorLine = ""
    var unsaved = false
    var preview: Preview?
    var pipe: FileHandle?
    var previous = 0
    var syncText = false
    var notes = [String]()
    private var customWidthVal = 1920
    private var customHeightVal = 1080
    private var customFpsVal = 60
    private var manualBitrateKbps = 20000
    private var lastStatusMessage = ""
    private var lastStatusIsError = false
    private var hostSettingsEmbedded = false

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

    static func sanitizedHostPassword(_ raw: String) -> String? {
        let pw = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (4...128).contains(pw.utf8.count),
              !pw.utf8.contains(where: { $0 < 32 || $0 == 127 }) else {
            return nil
        }
        return pw
    }

    func discoveredHostHasPassword(_ host: String) -> Bool {
        discoveredHasPassword[host] == true
    }

    func applyNearbyInfoLines(_ lines: [String]) {
        var hosts = [String]()
        for line in lines {
            let cols = line.split(separator: "\t", maxSplits: 5, omittingEmptySubsequences: false)
            guard let ipRaw = cols.first else { continue }
            let hostIP = String(ipRaw).trimmingCharacters(in: .whitespacesAndNewlines)
            guard !hostIP.isEmpty, !localAddresses.contains(hostIP) else { continue }
            hosts.append(hostIP)
            if cols.count > 1 {
                let name = String(cols[1]).trimmingCharacters(in: .whitespacesAndNewlines)
                if !name.isEmpty {
                    discoveredNames[hostIP] = name
                }
            }
            discoveredHasPassword[hostIP] = cols.count > 2 && cols[2] == "1"
            discoveredViaTailscale[hostIP] = cols.count > 5 && cols[5] == "tailscale"
        }
        discoveredHosts = hosts
    }

    func launchArguments(endpoint: String, record: String, usePassword: Bool? = nil) -> [String] {
        if usePassword ?? (useHostPassword.state == .on) {
            return ["connect-password", endpoint, localComputerName()]
        }
        return ["connect-artemis", endpoint, localComputerName()]
    }

    static func formatPIN(_ raw: String) -> String {
        raw.map(String.init).joined(separator: " ")
    }

    func controlTextDidChange(_ notification: Notification) {
        if let field = notification.object as? NSTextField, field === customWidthField || field === customHeightField {
            updateCustomAspectLabel()
            return
        }
        if let field = notification.object as? NSTextField, field === customFpsField {
            return
        }
        destinationChanged()
    }

    func controlTextDidEndEditing(_ notification: Notification) {
        guard let field = notification.object as? NSTextField else { return }
        if field === customWidthField || field === customHeightField {
            let w = Int(customWidthField.stringValue.trimmingCharacters(in: .whitespaces)) ?? customWidthVal
            let h = Int(customHeightField.stringValue.trimmingCharacters(in: .whitespaces)) ?? customHeightVal
            if let clamped = ResolutionCatalog.clampCustomResolution(width: w, height: h) {
                customWidthVal = clamped.w
                customHeightVal = clamped.h
            }
            customWidthField.stringValue = String(customWidthVal)
            customHeightField.stringValue = String(customHeightVal)
            rebuildResolutionPopup(selectingKey: "custom")
            savePersistedClientSettings()
            refreshChrome()
        } else if field === customFpsField {
            let raw = Int(customFpsField.stringValue.trimmingCharacters(in: .whitespaces)) ?? customFpsVal
            customFpsVal = max(10, min(500, raw))
            customFpsField.stringValue = String(customFpsVal)
            savePersistedClientSettings()
            refreshChrome()
        }
    }

    func comboBoxSelectionDidChange(_ notification: Notification) { destinationChanged() }

    private func destinationChanged() {
        guard process == nil else { return }
        clearRetry()
        refreshChrome()
    }

    private func clearRetry() {
        guard retryEndpoint != nil else { return }
        retry = nil
        refreshChrome()
    }

    func note(_ text: String) {
        notes.append(text)
        detail.stringValue = notes.joined(separator: " • ")
    }

    private func updateCustomAspectLabel() {
        let w = Int(customWidthField.stringValue.trimmingCharacters(in: .whitespaces)) ?? customWidthVal
        let h = Int(customHeightField.stringValue.trimmingCharacters(in: .whitespaces)) ?? customHeightVal
        if let clamped = ResolutionCatalog.clampCustomResolution(width: w, height: h) {
            let ar = ResolutionCatalog.aspectRatioString(width: clamped.w, height: clamped.h)
            customAspectLabel.stringValue = "→ \(ar)"
            customAspectLabel.textColor = ClientTheme.ok
        } else {
            customAspectLabel.stringValue = "640–7680 × 360–4320"
            customAspectLabel.textColor = ClientTheme.warn
        }
    }

    private func rebuildResolutionPopup(selectingKey: String? = nil) {
        let prevKey = selectingKey ?? selectedResolutionOption().key
        resolutionOptions = ResolutionCatalog.buildPresets(
            clientNative: clientNativeDisplay,
            clientSafeArea: clientSafeAreaDisplay,
            customWidth: customWidthVal,
            customHeight: customHeightVal
        )
        resolutionPopup.removeAllItems()
        resolutionPopup.addItems(withTitles: resolutionOptions.map(\.title))
        if let idx = resolutionOptions.firstIndex(where: { $0.key == prevKey }) {
            resolutionPopup.selectItem(at: idx)
        } else if let idx = resolutionOptions.firstIndex(where: { $0.key == "host_native" }) {
            resolutionPopup.selectItem(at: idx)
        }
    }

    private func rebuildFpsPopup(selectingFps: Int? = nil) {
        fpsOptions = ResolutionCatalog.fpsOptions(clientNativeHz: clientNativeDisplay?.hz)
        fpsPopup.removeAllItems()
        fpsPopup.addItems(withTitles: fpsOptions.map(\.title))
        if let target = selectingFps {
            if let idx = fpsOptions.firstIndex(where: { $0.value == target }) {
                fpsPopup.selectItem(at: idx)
                customFpsField.isHidden = true
            } else {
                fpsPopup.selectItem(at: max(0, fpsOptions.count - 1))
                customFpsVal = max(10, min(500, target))
                customFpsField.stringValue = String(customFpsVal)
                customFpsField.isHidden = false
            }
        }
    }

    func selectedResolutionOption() -> ResolutionOption {
        if resolutionOptions.isEmpty {
            resolutionOptions = ResolutionCatalog.buildPresets(
                clientNative: clientNativeDisplay,
                clientSafeArea: clientSafeAreaDisplay,
                customWidth: customWidthVal,
                customHeight: customHeightVal
            )
        }
        let idx = max(0, min(resolutionOptions.count - 1, resolutionPopup.indexOfSelectedItem))
        return resolutionOptions[idx]
    }

    func effectiveResolution() -> (w: Int, h: Int, ar: String) {
        let opt = selectedResolutionOption()
        let scalePct = Int((scaleSlider.doubleValue / 5.0).rounded()) * 5
        if opt.width == 0 || opt.height == 0 {
            return (0, 0, "")
        }
        let scaled = ResolutionCatalog.scaledDimensions(width: opt.width, height: opt.height, scalePercent: scalePct)
        return (scaled.w, scaled.h, ResolutionCatalog.aspectRatioString(width: scaled.w, height: scaled.h))
    }

    func selectedFps() -> Int {
        if fpsOptions.isEmpty {
            fpsOptions = ResolutionCatalog.fpsOptions(clientNativeHz: clientNativeDisplay?.hz)
        }
        let idx = max(0, min(fpsOptions.count - 1, fpsPopup.indexOfSelectedItem))
        let val = fpsOptions[idx].value
        if val < 0 {
            return max(10, min(500, customFpsVal))
        }
        return val
    }

    func selectedDisplayTargetKey() -> String {
        let idx = max(0, min(Self.displayTargetOptions.count - 1, displayTargetControl.selectedSegment))
        return Self.displayTargetOptions[idx].key
    }

    func selectedWebcamModeKey() -> String {
        let idx = max(0, min(Self.webcamModeOptions.count - 1, webcamPopup.indexOfSelectedItem))
        return Self.webcamModeOptions[idx].key
    }

    func selectedAudioChannelsKey() -> String {
        let idx = max(0, min(Self.audioChannelOptions.count - 1, audioChannelsPopup.indexOfSelectedItem))
        return Self.audioChannelOptions[idx].key
    }

    func selectedShortcutCaptureKey() -> String {
        let idx = max(0, min(Self.shortcutCaptureOptions.count - 1, shortcutCaptureControl.selectedSegment))
        return Self.shortcutCaptureOptions[idx].key
    }

    func recommendedBitrateKbps() -> Int {
        let eff = effectiveResolution()
        return ResolutionCatalog.recommendedBitrateKbps(
            width: eff.w,
            height: eff.h,
            fps: selectedFps(),
            yuv444: yuv444Option.state == .on
        )
    }

    private func formatMbps(_ kbps: Int) -> String {
        if kbps < 1000 || kbps % 1000 != 0 {
            return String(format: "%.1f Mbps", Double(kbps) / 1000.0).replacingOccurrences(of: ".", with: ",")
        }
        return "\(kbps / 1000) Mbps"
    }

    func clientVideoSummary() -> String {
        let targetIdx = max(0, min(Self.displayTargetOptions.count - 1, displayTargetControl.selectedSegment))
        let targetLabel = Self.displayTargetOptions[targetIdx].title
        let eff = effectiveResolution()
        let resText = eff.w == 0 ? "Nativa do Host" : "\(eff.w)×\(eff.h) (\(eff.ar))"
        let fps = selectedFps()
        let kbps = autoBitrateOption.state == .on ? recommendedBitrateKbps() : manualBitrateKbps
        let brText = autoBitrateOption.state == .on ? "Auto (\(formatMbps(kbps)))" : formatMbps(kbps)
        let cIdx = max(0, min(Self.codecOptions.count - 1, codecPopup.indexOfSelectedItem))
        let codec = Self.codecOptions[cIdx].key == "auto" ? "Auto" : Self.codecOptions[cIdx].key.uppercased()
        let chroma = yuv444Option.state == .on ? "4:4:4" : "4:2:0"
        let hdr = hdrOption.state == .on ? " · HDR" : ""
        let fs = windowModeControl.selectedSegment == 1 ? " · Tela cheia" : ""
        return "\(targetLabel) · \(resText) · \(fps) fps · \(brText) · \(codec) · \(chroma)\(hdr)\(fs)"
    }

    private func ensurePopupsPopulated() {
        if clientNativeDisplay == nil {
            let detected = ResolutionCatalog.detectClientDisplays()
            clientNativeDisplay = detected.native
            clientSafeAreaDisplay = detected.safeArea
        }
        if resolutionPopup.numberOfItems == 0 {
            rebuildResolutionPopup(selectingKey: "host_native")
        }
        if fpsPopup.numberOfItems == 0 {
            rebuildFpsPopup(selectingFps: 60)
        }
        if codecPopup.numberOfItems == 0 {
            codecPopup.addItems(withTitles: Self.codecOptions.map(\.title))
        }
        if audioChannelsPopup.numberOfItems == 0 {
            audioChannelsPopup.addItems(withTitles: Self.audioChannelOptions.map(\.title))
        }
        if webcamPopup.numberOfItems == 0 {
            webcamPopup.addItems(withTitles: Self.webcamModeOptions.map(\.title))
        }
    }

    func loadPersistedClientSettings() {
        ensurePopupsPopulated()
        customWidthVal = max(640, min(7680, defaults.object(forKey: "client.customWidth") as? Int ?? 1920)) & ~1
        customHeightVal = max(360, min(4320, defaults.object(forKey: "client.customHeight") as? Int ?? 1080)) & ~1
        customWidthField.stringValue = String(customWidthVal)
        customHeightField.stringValue = String(customHeightVal)

        var rKey = defaults.string(forKey: "client.resolution") ?? "host_native"
        if rKey == "native" { rKey = "host_native" }
        rebuildResolutionPopup(selectingKey: rKey)

        let scaleVal = max(50, min(200, defaults.object(forKey: "client.resolutionScale") as? Int ?? 100))
        scaleSlider.doubleValue = Double((scaleVal / 5) * 5)

        let fpsVal = defaults.object(forKey: "client.fps") as? Int ?? 60
        rebuildFpsPopup(selectingFps: fpsVal)

        let storedBr = defaults.integer(forKey: "client.bitrate")
        if storedBr <= 0 {
            autoBitrateOption.state = .on
            manualBitrateKbps = recommendedBitrateKbps()
        } else {
            autoBitrateOption.state = .off
            manualBitrateKbps = max(500, min(500_000, storedBr))
        }
        bitrateSlider.doubleValue = max(0.5, min(500, Double(manualBitrateKbps) / 1000.0))

        let cKey = defaults.string(forKey: "client.codec") ?? "auto"
        if let idx = Self.codecOptions.firstIndex(where: { $0.key == cKey }) {
            codecPopup.selectItem(at: idx)
        }

        let dtKey: String
        if let savedDt = defaults.string(forKey: "client.displayTarget") {
            dtKey = savedDt
        } else if defaults.bool(forKey: "client.matchDisplay") {
            dtKey = "host_match"
        } else {
            dtKey = "host"
        }
        if let idx = Self.displayTargetOptions.firstIndex(where: { $0.key == dtKey }) {
            displayTargetControl.selectedSegment = idx
        }

        let fsOn = (defaults.string(forKey: "client.windowMode") == "fullscreen") || defaults.bool(forKey: "client.fullscreen")
        windowModeControl.selectedSegment = fsOn ? 1 : 0

        let modeKey = defaults.string(forKey: "client.sessionMode") ?? "desktop"
        sessionModeControl.selectedSegment = modeKey == "game" ? 1 : 0
        yuv444Option.state = (defaults.object(forKey: "client.yuv444") as? Bool ?? (modeKey != "game")) ? .on : .off
        hdrOption.state = defaults.bool(forKey: "client.hdr") ? .on : .off
        vsyncOption.state = defaults.bool(forKey: "client.vsync") ? .on : .off
        framePacingOption.state = defaults.bool(forKey: "client.framePacing") ? .on : .off
        overlayOption.state = (defaults.object(forKey: "client.overlay") as? Bool ?? defaults.bool(forKey: "streamOverlay")) ? .on : .off

        audioOption.state = (defaults.object(forKey: "client.audio") as? Bool ?? true) ? .on : .off
        let chKey = defaults.string(forKey: "client.audioChannels") ?? "stereo"
        if let idx = Self.audioChannelOptions.firstIndex(where: { $0.key == chKey }) {
            audioChannelsPopup.selectItem(at: idx)
        }
        audioFecOption.state = (defaults.object(forKey: "client.audioFec") as? Bool ?? true) ? .on : .off
        micOption.state = defaults.bool(forKey: "client.mic") ? .on : .off

        let mKey = defaults.string(forKey: "client.mouseMode") ?? "absolute"
        mouseModeControl.selectedSegment = mKey == "relative" ? 1 : 0

        let scKey = defaults.string(forKey: "client.captureSystemShortcuts") ?? "fullscreen"
        if let idx = Self.shortcutCaptureOptions.firstIndex(where: { $0.key == scKey }) {
            shortcutCaptureControl.selectedSegment = idx
        } else {
            shortcutCaptureControl.selectedSegment = 1
        }

        gamepadsOption.state = (defaults.object(forKey: "client.gamepads") as? Bool ?? true) ? .on : .off
        rumbleOption.state = (defaults.object(forKey: "client.rumble") as? Bool ?? true) ? .on : .off
        clipboardOption.state = defaults.bool(forKey: "client.clipboard") ? .on : .off

        let camKey: String
        if let stored = defaults.string(forKey: "client.webcamMode") {
            camKey = stored
        } else if defaults.bool(forKey: "client.cameraObs") {
            camKey = "obs"
        } else if defaults.bool(forKey: "client.cameraPreview") {
            camKey = "preview"
        } else {
            camKey = "off"
        }
        if let idx = Self.webcamModeOptions.firstIndex(where: { $0.key == camKey }) {
            webcamPopup.selectItem(at: idx)
        }
    }

    func savePersistedClientSettings() {
        ensurePopupsPopulated()
        defaults.set(selectedResolutionOption().key, forKey: "client.resolution")
        defaults.set(customWidthVal, forKey: "client.customWidth")
        defaults.set(customHeightVal, forKey: "client.customHeight")
        let scalePct = Int((scaleSlider.doubleValue / 5.0).rounded()) * 5
        defaults.set(scalePct, forKey: "client.resolutionScale")
        defaults.set(selectedFps(), forKey: "client.fps")
        let storedBr = autoBitrateOption.state == .on ? 0 : manualBitrateKbps
        defaults.set(storedBr, forKey: "client.bitrate")
        let cIdx = max(0, min(Self.codecOptions.count - 1, codecPopup.indexOfSelectedItem))
        defaults.set(Self.codecOptions[cIdx].key, forKey: "client.codec")
        let dtKey = selectedDisplayTargetKey()
        defaults.set(dtKey, forKey: "client.displayTarget")
        defaults.set(dtKey == "host_match", forKey: "client.matchDisplay")
        let fsOn = windowModeControl.selectedSegment == 1
        defaults.set(fsOn ? "fullscreen" : "windowed", forKey: "client.windowMode")
        defaults.set(fsOn, forKey: "client.fullscreen")
        defaults.set(sessionModeControl.selectedSegment == 1 ? "game" : "desktop", forKey: "client.sessionMode")
        defaults.set(yuv444Option.state == .on, forKey: "client.yuv444")
        defaults.set(hdrOption.state == .on, forKey: "client.hdr")
        defaults.set(vsyncOption.state == .on, forKey: "client.vsync")
        defaults.set(framePacingOption.state == .on, forKey: "client.framePacing")
        defaults.set(overlayOption.state == .on, forKey: "client.overlay")
        defaults.set(overlayOption.state == .on, forKey: "streamOverlay")
        defaults.set(audioOption.state == .on, forKey: "client.audio")
        defaults.set(selectedAudioChannelsKey(), forKey: "client.audioChannels")
        defaults.set(audioFecOption.state == .on, forKey: "client.audioFec")
        defaults.set(micOption.state == .on, forKey: "client.mic")
        defaults.set(mouseModeControl.selectedSegment == 1 ? "relative" : "absolute", forKey: "client.mouseMode")
        defaults.set(selectedShortcutCaptureKey(), forKey: "client.captureSystemShortcuts")
        defaults.set(gamepadsOption.state == .on, forKey: "client.gamepads")
        defaults.set(rumbleOption.state == .on, forKey: "client.rumble")
        defaults.set(clipboardOption.state == .on, forKey: "client.clipboard")
        let camKey = selectedWebcamModeKey()
        defaults.set(camKey, forKey: "client.webcamMode")
        defaults.set(camKey == "obs", forKey: "client.cameraObs")
        defaults.set(camKey == "preview", forKey: "client.cameraPreview")
    }

    @objc func authorizeMic(_ sender: NSButton) {
        savePersistedClientSettings()
        guard sender.state == .on, process == nil else {
            refreshChrome()
            return
        }
        awaitingPermission = true
        refreshChrome()
        AVCaptureDevice.requestAccess(for: .audio) { allowed in
            DispatchQueue.main.async {
                self.awaitingPermission = false
                if !allowed || AVCaptureDevice.default(for: .audio) == nil {
                    sender.state = .off
                    self.savePersistedClientSettings()
                    self.show("Microfone ausente ou acesso negado em Privacidade e Segurança.", error: true)
                }
                self.refreshChrome()
            }
        }
    }

    @objc func webcamModeChanged() {
        savePersistedClientSettings()
        guard selectedWebcamModeKey() != "off", process == nil else {
            refreshChrome()
            return
        }
        awaitingPermission = true
        refreshChrome()
        AVCaptureDevice.requestAccess(for: .video) { allowed in
            DispatchQueue.main.async {
                self.awaitingPermission = false
                if !allowed || AVCaptureDevice.default(for: .video) == nil {
                    self.webcamPopup.selectItem(at: 0)
                    self.savePersistedClientSettings()
                    self.show("Câmera ausente ou acesso negado em Privacidade e Segurança.", error: true)
                }
                self.refreshChrome()
            }
        }
    }

    func stopExtras() {
        syncText = false
        if let link = preview { link.queue.async { link.capture.stopRunning() } }
        preview = nil
        pipe = nil
    }

    private static let pngSig = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
    private static func validClipBasename(_ name: String) -> Bool {
        !name.isEmpty && name.utf8.count <= 255 && name != "." && name != ".."
            && !name.contains("/") && !name.contains("\\")
            && !name.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) })
    }
    private static func saveUniqueClipboardFile(name: String, data: Data) -> URL? {
        guard validClipBasename(name), data.count <= 3_900_000,
              let dl = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first else { return nil }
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
        do { try data.write(to: candidate, options: .atomic); return candidate }
        catch { return nil }
    }
    func pollText() {
        guard syncText, let link = preview, previous != NSPasteboard.general.changeCount else { return }
        let board = NSPasteboard.general
        previous = board.changeCount
        // 1. Single regular file URL (<= 3.9 MB) -> kind 32 subtype 2.
        if let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL],
           urls.count == 1, let url = urls.first, url.isFileURL,
           let vals = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
           vals.isRegularFile == true, let sz = vals.fileSize, sz <= 3_900_000,
           Self.validClipBasename(url.lastPathComponent),
           let fileData = try? Data(contentsOf: url), fileData.count <= 3_900_000 {
            let nameBytes = Data(url.lastPathComponent.utf8)
            var payload = Data([2, UInt8((nameBytes.count >> 8) & 0xff), UInt8(nameBytes.count & 0xff)])
            payload.append(nameBytes)
            payload.append(fileData)
            if payload.count <= 4 * 1024 * 1024 {
                link.queue.async { link.send(32, payload) }
                return
            }
        }
        // 2. PNG or TIFF image -> kind 32 subtype 1 (PNG).
        if let png = board.data(forType: .png), png.count >= 8, png.count <= 3_900_000, png.starts(with: Self.pngSig) {
            var payload = Data([1])
            payload.append(png)
            link.queue.async { link.send(32, payload) }
            return
        }
        if let tiff = board.data(forType: .tiff),
           let rep = NSBitmapImageRep(data: tiff),
           let png = rep.representation(using: .png, properties: [:]),
           png.count >= 8, png.count <= 3_900_000 {
            var payload = Data([1])
            payload.append(png)
            link.queue.async { link.send(32, payload) }
            return
        }
        // 3. Fallback UTF-8 text (<= 16 KiB) -> kind 1.
        guard let text = board.string(forType: .string), (1...16384).contains(text.utf8.count) else { return }
        link.queue.async { link.send(1, Data(text.utf8)) }
    }

    func devices(_ event: String) -> Bool {
        let parts = event.split(separator: " ")
        if event == "sound-received" { note("Áudio recebido"); return true }
        if event == "mic-on" { note("Microfone autorizado"); return true }
        if event == "mic-denied" { note("Microfone recusado"); return true }
        if parts.count == 2, parts[0] == "accepted", let mask = Int(parts[1]) {
            let camKey = selectedWebcamModeKey()
            if clipboardOption.state == .on && mask & 1 == 0 { note("Texto recusado") }
            if camKey == "preview" && mask & 2 == 0 { note("Webcam recusada") }
            if camKey == "obs" && mask & 8 == 0 { note("Câmera OBS recusada") }
            if mask & 4 != 0 { note("Tela selecionada") }
            return true
        }
        if parts.count == 3, parts[0] == "extras", let mask = Int(parts[1]), let file = pipe {
            let link = Preview(file, String(parts[2]))
            preview = link
            if mask & 1 != 0 && clipboardOption.state == .on {
                previous = NSPasteboard.general.changeCount
                syncText = true
                note("Texto ativo")
            }
            let camKey = selectedWebcamModeKey()
            link.publish = mask & 8 != 0 && camKey == "obs"
            if link.publish || (mask & 2 != 0 && camKey == "preview") {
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
        if parts.count == 3, parts[0] == "extra", parts[1] == "32", syncText,
           let raw = Data(base64Encoded: String(parts[2])), raw.count >= 2, raw.count <= 4 * 1024 * 1024 {
            let board = NSPasteboard.general
            if raw[0] == 1 {
                let png = raw.dropFirst()
                if png.count >= 8 && png.starts(with: Self.pngSig) {
                    board.clearContents()
                    board.setData(Data(png), forType: .png)
                    previous = board.changeCount
                }
            } else if raw[0] == 2 && raw.count >= 3 {
                let nlen = (Int(raw[1]) << 8) | Int(raw[2])
                if nlen > 0 && nlen <= 255 && raw.count >= 3 + nlen,
                   let name = String(data: raw.subdata(in: 3..<(3 + nlen)), encoding: .utf8) {
                    let fileData = raw.subdata(in: (3 + nlen)..<raw.count)
                    if let saved = Self.saveUniqueClipboardFile(name: name, data: fileData) {
                        board.clearContents()
                        board.writeObjects([saved as NSURL])
                        previous = board.changeCount
                        note("Arquivo recebido: \(saved.lastPathComponent)")
                    }
                }
            }
            return true
        }
        return false
    }

    // Navigation actions
    @objc private func switchTab() {
        settingsOpen = false
        applyViewVisibility()
    }
    @objc func toggleSettings() {
        if !settingsOpen {
            settingsTab = tabs.selectedSegment
            settingsScopeTabs.selectedSegment = settingsTab
        }
        settingsOpen.toggle()
        applyViewVisibility()
    }
    @objc func switchSettingsScope() {
        settingsTab = settingsScopeTabs.selectedSegment
        applyViewVisibility()
    }
    @objc func openClientSettings() {
        settingsTab = 0
        settingsScopeTabs.selectedSegment = 0
        settingsOpen = true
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
        clientScroll.isHidden = settingsOpen || onHost
        hostView.isHidden = settingsOpen || !onHost
        settingsContainer.isHidden = !settingsOpen

        if settingsOpen {
            let showingHostSettings = settingsTab == 1
            hostPanel.setSettingsVisible(showingHostSettings)
            settingsScroll.documentView = showingHostSettings ? hostSettingsDoc : clientSettingsDoc
            if let doc = settingsScroll.documentView {
                doc.scroll(NSPoint(x: 0, y: showingHostSettings ? doc.bounds.height : 0))
            }
            settingsButton.title = "← Voltar"
        } else {
            hostPanel.setSettingsVisible(false)
            settingsButton.title = "⚙ Config."
        }
        refreshChrome()
    }

    @objc private func optionChanged() {
        if senderIsResolutionOrFps() {
            let resOpt = selectedResolutionOption()
            customResRow.isHidden = !resOpt.isCustom
            let idx = max(0, min(fpsOptions.count - 1, fpsPopup.indexOfSelectedItem))
            customFpsField.isHidden = fpsOptions[idx].value >= 0
        }
        if autoBitrateOption.state == .on {
            let rec = recommendedBitrateKbps()
            manualBitrateKbps = rec
            bitrateSlider.doubleValue = max(0.5, min(500, Double(rec) / 1000.0))
        }
        savePersistedClientSettings()
        refreshChrome()
        if uiBuilt && settingsOpen && settingsTab == 0 {
            layoutClientSettings()
        }
    }

    private func senderIsResolutionOrFps() -> Bool { true }

    @objc private func scaleSliderChanged() {
        let snapped = (scaleSlider.doubleValue / 5.0).rounded() * 5.0
        scaleSlider.doubleValue = snapped
        if autoBitrateOption.state == .on {
            manualBitrateKbps = recommendedBitrateKbps()
            bitrateSlider.doubleValue = max(0.5, min(500, Double(manualBitrateKbps) / 1000.0))
        }
        savePersistedClientSettings()
        refreshChrome()
    }

    @objc private func bitrateSliderChanged() {
        autoBitrateOption.state = .off
        let rawMbps = (bitrateSlider.doubleValue * 2.0).rounded() / 2.0
        manualBitrateKbps = max(500, min(500_000, Int((rawMbps * 1000.0).rounded())))
        bitrateSlider.doubleValue = Double(manualBitrateKbps) / 1000.0
        savePersistedClientSettings()
        refreshChrome()
    }

    @objc private func resetBitrateToDefault() {
        autoBitrateOption.state = .on
        manualBitrateKbps = recommendedBitrateKbps()
        bitrateSlider.doubleValue = max(0.5, min(500, Double(manualBitrateKbps) / 1000.0))
        savePersistedClientSettings()
        refreshChrome()
    }

    @objc func sessionModeChanged() {
        ensurePopupsPopulated()
        let isGame = sessionModeControl.selectedSegment == 1
        yuv444Option.state = isGame ? .off : .on
        mouseModeControl.selectedSegment = isGame ? 1 : 0
        vsyncOption.state = .off
        audioFecOption.state = .on
        if autoBitrateOption.state == .on {
            manualBitrateKbps = recommendedBitrateKbps()
            bitrateSlider.doubleValue = max(0.5, min(500, Double(manualBitrateKbps) / 1000.0))
        }
        savePersistedClientSettings()
        refreshChrome()
    }

    @objc private func toggleUseHostPassword() {
        hostPasswordField.isHidden = useHostPassword.state != .on
        if useHostPassword.state == .on {
            window.makeFirstResponder(hostPasswordField)
        } else {
            hostPasswordField.stringValue = ""
        }
        rebuildClientHome()
    }

    @objc private func openClientAccessibility() {
        hostPanel.openAccessibilitySettings()
    }

    @objc private func openBenchmark() {
        let candidates = [
            URL(fileURLWithPath: FileManager.default.currentDirectoryPath).appendingPathComponent("benchmark.html"),
            Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("benchmark.html"),
            URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("orca/workspaces/projeto-streaming/chinook/benchmark.html")
        ]
        if let found = candidates.first(where: { FileManager.default.fileExists(atPath: $0.path) }) {
            NSWorkspace.shared.open(found)
        } else {
            let alert = NSAlert()
            alert.messageText = "Benchmark ainda não gerado"
            alert.informativeText = "Execute `python3 ferramentas/benchmark.py` na pasta do projeto para medir este Mac e gerar benchmark.html."
            alert.runModal()
        }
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
            ip.stringValue = current
        }
    }

    @objc private func connectManual() {
        connect()
    }

    @objc private func connectSavedDevice(_ sender: NSButton) {
        guard sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
        let dev = savedDevices.devices[sender.tag]
        if process != nil && activeEndpoint == dev.endpoint {
            connect()
            return
        }
        guard process == nil else { return }
        ip.stringValue = dev.address
        useHostPassword.state = .off
        hostPasswordField.isHidden = true
        connect()
    }

    @objc private func pairDiscoveredHost(_ sender: NSButton) {
        guard process == nil, !awaitingPermission else { return }
        let unseen = unseenDiscoveredHosts()
        guard sender.tag >= 0, sender.tag < unseen.count else { return }
        ip.stringValue = unseen[sender.tag]
        useHostPassword.state = .off
        hostPasswordField.isHidden = true
        connect()
    }

    @objc private func connectDiscoveredHostWithPassword(_ sender: NSButton) {
        guard process == nil, !awaitingPermission else { return }
        let unseen = unseenDiscoveredHosts()
        guard sender.tag >= 0, sender.tag < unseen.count else { return }
        let host = unseen[sender.tag]
        let name = discoveredNames[host] ?? host

        let alert = NSAlert()
        alert.messageText = "Entrar com senha em \(name)"
        alert.informativeText = "Digite a senha permanente cadastrada em \(host) para parear e conectar sem precisar do PIN."
        let field = NSSecureTextField(frame: NSMakeRect(0, 0, 320, 26))
        field.placeholderString = "Senha permanente do host"
        alert.accessoryView = field
        alert.addButton(withTitle: "Conectar")
        let cancelBtn = alert.addButton(withTitle: "Cancelar")
        cancelBtn.keyEquivalent = "\u{1b}"
        alert.layout()
        alert.window.initialFirstResponder = field

        guard alert.runModal() == .alertFirstButtonReturn else { return }
        connectWithHostPassword(host: host, password: field.stringValue)
    }

    func connectWithHostPassword(host: String, password: String) {
        guard process == nil, !awaitingPermission else { return }
        guard let destination = StreamAddress(host), destination.isLocal else {
            show("Use IPv4 ou IPv6 local sem a porta, como 192.168.1.10 ou 100.x.y.z.", error: true)
            return
        }
        guard let pw = Self.sanitizedHostPassword(password) else {
            show("Digite a senha permanente do host (4 a 128 caracteres).", error: true)
            return
        }
        ip.stringValue = host
        _ = startConnection(host: host, destination: destination, password: pw)
    }

    @objc private func toggleSavedFavorite(_ sender: NSButton) {
        guard sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
        savedDevices.toggleFavorite(endpoint: savedDevices.devices[sender.tag].endpoint)
        syncComboBox()
        rebuildClientHome()
    }

    @objc private func renameSavedDevice(_ sender: NSButton) {
        guard sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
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
            rebuildClientHome()
        }
    }

    func forgetDevice(endpoint: String, purgeKeychain: Bool = true) {
        guard let removed = savedDevices.forget(endpoint: endpoint) else { return }
        deviceStatuses.removeValue(forKey: endpoint)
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
        if uiBuilt { rebuildClientHome() }
    }

    @objc private func forgetSavedDevice(_ sender: NSButton) {
        guard sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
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

    @objc private func sessionBannerAction() {
        if process != nil {
            connect()
        } else if let retryInfo = retry {
            ip.stringValue = retryInfo.endpoint.replacingOccurrences(of: ":4343", with: "")
            connect()
        } else {
            lastStatusMessage = ""
            lastStatusIsError = false
            rebuildClientHome()
        }
    }

    func unseenDiscoveredHosts() -> [String] {
        let savedEndpoints = Set(savedDevices.devices.map(\.endpoint))
        return discoveredHosts.filter { host in
            guard let ep = StreamAddress(host)?.endpoint else { return false }
            return !savedEndpoints.contains(ep)
        }
    }

    func makeDiscoveredHostRowViews(host: String, index: Int, x: CGFloat, y: CGFloat, width: CGFloat) -> (views: [NSView], height: CGFloat) {
        let hasPassword = discoveredHostHasPassword(host)
        let rowH: CGFloat = 54
        let row = ClientSurface(frame: NSMakeRect(x, y, width, rowH), fill: ClientTheme.accentSoft, border: ClientTheme.line, radius: 9)

        let rightPad: CGFloat = 12
        let pairW: CGFloat = 84
        let pwW: CGFloat = 142
        let btnGap: CGFloat = 8
        let pairX = x + width - rightPad - pairW
        let textX = x + 14
        let textW = hasPassword ? (pairX - btnGap - pwW - textX - 10) : (pairX - textX - 10)

        let name = discoveredNames[host] ?? host
        let titleLbl = NSTextField(labelWithString: "● \(name)")
        titleLbl.frame = NSMakeRect(textX, y + 9, textW, 18)
        titleLbl.font = .systemFont(ofSize: 13, weight: .semibold)
        titleLbl.textColor = ClientTheme.text
        titleLbl.lineBreakMode = .byTruncatingTail

        var subParts = [host]
        if discoveredViaTailscale[host] == true { subParts.append("Tailscale") }
        if hasPassword { subParts.append("Senha disponível") }
        let subLbl = NSTextField(labelWithString: subParts.joined(separator: " · "))
        subLbl.frame = NSMakeRect(textX, y + 29, textW, 15)
        subLbl.font = .monospacedSystemFont(ofSize: 10.5, weight: .regular)
        subLbl.textColor = ClientTheme.dim
        subLbl.lineBreakMode = .byTruncatingTail

        var views: [NSView] = [row, titleLbl, subLbl]
        if hasPassword {
            let pwBtn = NSButton(title: "Entrar com senha", target: self, action: #selector(connectDiscoveredHostWithPassword(_:)))
            pwBtn.tag = index
            pwBtn.bezelStyle = .rounded
            pwBtn.frame = NSMakeRect(pairX - btnGap - pwW, y + 13, pwW, 28)
            pwBtn.isEnabled = process == nil && !awaitingPermission
            pwBtn.identifier = NSUserInterfaceItemIdentifier("discovered.password.\(host)")
            views.append(pwBtn)
        }

        let pairBtn = NSButton(title: "Parear", target: self, action: #selector(pairDiscoveredHost(_:)))
        pairBtn.tag = index
        pairBtn.bezelStyle = .rounded
        pairBtn.frame = NSMakeRect(pairX, y + 13, pairW, 28)
        pairBtn.bezelColor = ClientTheme.blue
        pairBtn.isEnabled = process == nil && !awaitingPermission
        pairBtn.identifier = NSUserInterfaceItemIdentifier("discovered.pair.\(host)")
        views.append(pairBtn)

        return (views, rowH)
    }

    private func statusInfo(for dev: SavedDevice) -> (label: String, color: NSColor, bg: NSColor, border: NSColor) {
        if process != nil && activeEndpoint == dev.endpoint {
            if stage == "connected" {
                return ("● Conectado", ClientTheme.ok, ClientTheme.okSoft, ClientTheme.ok)
            }
            return ("● Conectando…", ClientTheme.blue, ClientTheme.accentSoft, ClientTheme.blue)
        }
        if let probed = deviceStatuses[dev.endpoint] {
            if probed.online {
                if probed.busy {
                    return ("● Em sessão", ClientTheme.warn, ClientTheme.warnSoft, ClientTheme.line)
                }
                let rtt = probed.rtt_ms.map { " · \($0) ms" } ?? ""
                return ("● Online\(rtt)", ClientTheme.ok, ClientTheme.okSoft, ClientTheme.line)
            }
            return ("● Offline", ClientTheme.dim, ClientTheme.soft, ClientTheme.line)
        }
        if discoveredHosts.contains(where: { StreamAddress($0)?.endpoint == dev.endpoint }) {
            return ("● Online", ClientTheme.ok, ClientTheme.okSoft, ClientTheme.line)
        }
        return (initialProbeDone ? "● Offline" : "○ Verificando…", ClientTheme.dim, ClientTheme.soft, ClientTheme.line)
    }

    private func rebuildClientHome() {
        guard uiBuilt else { return }
        for sub in clientDoc.subviews { sub.removeFromSuperview() }

        let x: CGFloat = 18
        let w: CGFloat = Self.contentW
        var y: CGFloat = 16

        // Host PIN alert banner (only when Host needs PIN while viewing Client)
        if hostPanel.hasPendingRequest {
            let banner = ClientSurface(frame: NSMakeRect(x, y, w, 44), fill: ClientTheme.accentSoft, border: ClientTheme.blue, radius: 10)
            clientDoc.addSubview(banner)
            hostPinBannerLabel.frame = NSMakeRect(x + 14, y + 13, w - 150, 18)
            hostPinBannerLabel.font = .systemFont(ofSize: 12.5, weight: .semibold)
            hostPinBannerLabel.textColor = ClientTheme.blue
            hostPinBannerLabel.isHidden = false
            clientDoc.addSubview(hostPinBannerLabel)
            hostPinBannerBtn.frame = NSMakeRect(x + w - 130, y + 8, 118, 28)
            hostPinBannerBtn.bezelColor = ClientTheme.blue
            hostPinBannerBtn.isHidden = false
            clientDoc.addSubview(hostPinBannerBtn)
            y += 56
        }

        // Contextual active session / PIN pairing / error banner (hidden when completely idle)
        let showSessionCard = process != nil || !comparison.isHidden || retry != nil || (!lastStatusMessage.isEmpty && lastStatusIsError)
        if showSessionCard {
            let pairing = !comparison.isHidden
            let cardH: CGFloat = pairing ? 92 : 76
            sessionStatusBanner.frame = NSMakeRect(x, y, w, cardH)
            if pairing {
                sessionStatusBanner.fill = ClientTheme.accentSoft
                sessionStatusBanner.border = ClientTheme.blue
            } else if lastStatusIsError {
                sessionStatusBanner.fill = ClientTheme.errSoft
                sessionStatusBanner.border = ClientTheme.danger
            } else if process != nil && stage == "connected" {
                sessionStatusBanner.fill = ClientTheme.okSoft
                sessionStatusBanner.border = ClientTheme.ok
            } else {
                sessionStatusBanner.fill = ClientTheme.soft
                sessionStatusBanner.border = ClientTheme.line
            }
            clientDoc.addSubview(sessionStatusBanner)

            if pairing {
                comparison.frame = NSMakeRect(x + 16, y + 22, 152, 48)
                comparison.font = .monospacedDigitSystemFont(ofSize: 32, weight: .semibold)
                comparison.textColor = ClientTheme.blue
                clientDoc.addSubview(comparison)
                status.frame = NSMakeRect(x + 174, y + 22, w - 294, 48)
            } else {
                status.frame = NSMakeRect(x + 16, y + 12, w - 140, 28)
                detail.frame = NSMakeRect(x + 16, y + 40, w - 140, 26)
                detail.font = .systemFont(ofSize: 11)
                detail.textColor = ClientTheme.dim
                clientDoc.addSubview(detail)
            }
            status.font = .systemFont(ofSize: 12.5, weight: .semibold)
            clientDoc.addSubview(status)

            if process != nil {
                sessionActionButton.title = stage == "connected" ? "Desconectar" : "Cancelar"
                sessionActionButton.bezelColor = stage == "connected" ? .systemRed : nil
            } else if retry != nil {
                sessionActionButton.title = "Reconectar"
                sessionActionButton.bezelColor = ClientTheme.blue
            } else {
                sessionActionButton.title = "Fechar"
                sessionActionButton.bezelColor = nil
            }
            sessionActionButton.frame = NSMakeRect(x + w - 116, y + (cardH - 30) / 2, 102, 30)
            clientDoc.addSubview(sessionActionButton)
            y += cardH + 14
        }

        // HERO SECTION 1: Meus Computadores (prominent, top of screen, live status + per-card Conectar!)
        let items = savedDevices.devices
        let onlineCount = items.filter { dev in
            deviceStatuses[dev.endpoint]?.online == true ||
            discoveredHosts.contains(where: { StreamAddress($0)?.endpoint == dev.endpoint })
        }.count
        let headerLabel = NSTextField(labelWithString: "Meus Computadores")
        headerLabel.frame = NSMakeRect(x, y + 4, 210, 22)
        headerLabel.font = .systemFont(ofSize: 16, weight: .semibold)
        headerLabel.textColor = ClientTheme.text
        clientDoc.addSubview(headerLabel)

        let summaryText: String
        if items.isEmpty {
            summaryText = "Nenhum salvo"
        } else if probing && !initialProbeDone {
            summaryText = "Verificando \(items.count)…"
        } else {
            summaryText = "\(onlineCount) online · \(items.count) \(items.count == 1 ? "salvo" : "salvos")"
        }
        let countBadge = NSTextField(labelWithString: summaryText)
        countBadge.frame = NSMakeRect(x + 214, y + 7, w - 324, 18)
        countBadge.font = .systemFont(ofSize: 11.5, weight: .semibold)
        countBadge.textColor = onlineCount > 0 ? ClientTheme.ok : ClientTheme.dim
        countBadge.alignment = .right
        clientDoc.addSubview(countBadge)

        scanButton.frame = NSMakeRect(x + w - 100, y, 100, 28)
        scanButton.controlSize = .small
        scanButton.isEnabled = process == nil && !scanning
        clientDoc.addSubview(scanButton)
        y += 36

        if items.isEmpty {
            let emptyCard = ClientSurface(frame: NSMakeRect(x, y, w, 92), fill: ClientTheme.card, border: ClientTheme.line, radius: 12)
            clientDoc.addSubview(emptyCard)
            let emptyIcon = NSImageView(frame: NSMakeRect(x + 18, y + 28, 36, 36))
            emptyIcon.image = NSImage(systemSymbolName: "desktopcomputer", accessibilityDescription: nil)
            emptyIcon.contentTintColor = ClientTheme.dim
            clientDoc.addSubview(emptyIcon)
            let emptyTitle = NSTextField(labelWithString: "Nenhum computador salvo ainda")
            emptyTitle.frame = NSMakeRect(x + 68, y + 24, w - 88, 20)
            emptyTitle.font = .systemFont(ofSize: 13.5, weight: .semibold)
            emptyTitle.textColor = ClientTheme.text
            clientDoc.addSubview(emptyTitle)
            let emptySub = NSTextField(wrappingLabelWithString: "Pareie com um computador encontrado na rede abaixo ou informe o IP em \"Conectar por IP\". Depois ele aparecerá aqui com o estado ao vivo.")
            emptySub.frame = NSMakeRect(x + 68, y + 46, w - 88, 34)
            emptySub.font = .systemFont(ofSize: 11.5)
            emptySub.textColor = ClientTheme.dim
            clientDoc.addSubview(emptySub)
            y += 106
        } else {
            let busyGlobal = process != nil
            for (idx, dev) in items.enumerated() {
                let st = statusInfo(for: dev)
                let cardH: CGFloat = 72
                let card = ClientSurface(
                    frame: NSMakeRect(x, y, w, cardH),
                    fill: ClientTheme.card,
                    border: (process != nil && activeEndpoint == dev.endpoint) ? ClientTheme.blue : ClientTheme.line,
                    radius: 11
                )
                clientDoc.addSubview(card)

                // Favorite star
                let star = NSButton(title: dev.favorite ? "★" : "☆", target: self, action: #selector(toggleSavedFavorite(_:)))
                star.tag = idx
                star.isBordered = false
                star.frame = NSMakeRect(x + 10, y + 22, 24, 28)
                star.font = .systemFont(ofSize: 15)
                star.contentTintColor = dev.favorite ? .systemOrange : ClientTheme.dim
                clientDoc.addSubview(star)

                // Computer icon tile
                let iconTile = ClientSurface(frame: NSMakeRect(x + 38, y + 16, 40, 40), fill: st.bg, border: nil, radius: 9)
                clientDoc.addSubview(iconTile)
                let icon = NSImageView(frame: NSMakeRect(x + 48, y + 26, 20, 20))
                icon.image = NSImage(systemSymbolName: "desktopcomputer", accessibilityDescription: nil)
                icon.contentTintColor = st.color
                clientDoc.addSubview(icon)

                // Name + status pill + IP/capabilities subtitle
                let title = NSTextField(labelWithString: dev.title)
                title.frame = NSMakeRect(x + 90, y + 13, 210, 20)
                title.font = .systemFont(ofSize: 14, weight: .semibold)
                title.textColor = ClientTheme.text
                title.lineBreakMode = .byTruncatingTail
                clientDoc.addSubview(title)

                let pill = NSTextField(labelWithString: st.label)
                pill.frame = NSMakeRect(x + 90, y + 36, 138, 16)
                pill.font = .systemFont(ofSize: 11.5, weight: .semibold)
                pill.textColor = st.color
                clientDoc.addSubview(pill)

                var metaParts = [dev.address]
                if let p = deviceStatuses[dev.endpoint] {
                    if p.virtual_display { metaParts.append("Virtual") }
                    if p.has_password { metaParts.append("Senha") }
                }
                let sub = NSTextField(labelWithString: metaParts.joined(separator: " · "))
                sub.frame = NSMakeRect(x + 90, y + 52, 290, 15)
                sub.font = .monospacedSystemFont(ofSize: 10.5, weight: .regular)
                sub.textColor = ClientTheme.dim
                sub.lineBreakMode = .byTruncatingTail
                clientDoc.addSubview(sub)

                // Per-card actions (Conectar + Rename + Forget)
                let isThisActive = busyGlobal && activeEndpoint == dev.endpoint
                let isThisRetry = !busyGlobal && retry?.endpoint == dev.endpoint
                let connectBtn = NSButton(
                    title: isThisActive ? (stage == "connected" ? "Desconectar" : "Cancelar") : (isThisRetry ? "Reconectar" : "Conectar"),
                    target: self,
                    action: #selector(connectSavedDevice(_:))
                )
                connectBtn.tag = idx
                connectBtn.bezelStyle = .rounded
                connectBtn.frame = NSMakeRect(x + w - 184, y + 20, 108, 32)
                connectBtn.bezelColor = isThisActive ? .systemRed : ClientTheme.blue
                connectBtn.isEnabled = !busyGlobal || isThisActive
                clientDoc.addSubview(connectBtn)

                let renameBtn = NSButton(title: "✎", target: self, action: #selector(renameSavedDevice(_:)))
                renameBtn.tag = idx
                renameBtn.bezelStyle = .rounded
                renameBtn.frame = NSMakeRect(x + w - 70, y + 21, 30, 30)
                renameBtn.toolTip = "Renomear computador"
                renameBtn.isEnabled = !busyGlobal
                clientDoc.addSubview(renameBtn)

                let forgetBtn = NSButton(title: "×", target: self, action: #selector(forgetSavedDevice(_:)))
                forgetBtn.tag = idx
                forgetBtn.bezelStyle = .rounded
                forgetBtn.frame = NSMakeRect(x + w - 36, y + 21, 28, 30)
                forgetBtn.contentTintColor = ClientTheme.danger
                forgetBtn.toolTip = "Esquecer computador"
                forgetBtn.isEnabled = !busyGlobal
                clientDoc.addSubview(forgetBtn)

                y += cardH + 10
            }
            y += 6
        }

        // SECTION 2: Discovered LAN + Tailscale hosts not yet saved
        let unseen = unseenDiscoveredHosts()
        if !unseen.isEmpty {
            let lanHeader = NSTextField(labelWithString: "Encontrados na rede / Tailscale")
            lanHeader.frame = NSMakeRect(x, y, 300, 18)
            lanHeader.font = .systemFont(ofSize: 13, weight: .semibold)
            lanHeader.textColor = ClientTheme.dim
            clientDoc.addSubview(lanHeader)
            y += 24
            for (idx, host) in unseen.enumerated() {
                let row = makeDiscoveredHostRowViews(host: host, index: idx, x: x, y: y, width: w)
                for view in row.views {
                    clientDoc.addSubview(view)
                }
                y += row.height + 8
            }
            y += 8
        }

        // SECTION 3: Conectar por IP (inline Connect button — NO bottom bar button!)
        let pwVisible = useHostPassword.state == .on
        let manualH: CGFloat = pwVisible ? 140 : 108
        let manualCard = ClientSurface(frame: NSMakeRect(x, y, w, manualH), fill: ClientTheme.card, border: ClientTheme.line, radius: 11)
        clientDoc.addSubview(manualCard)

        let mTitle = NSTextField(labelWithString: "Conectar por IP")
        mTitle.frame = NSMakeRect(x + 16, y + 14, 240, 18)
        mTitle.font = .systemFont(ofSize: 13.5, weight: .semibold)
        mTitle.textColor = ClientTheme.text
        clientDoc.addSubview(mTitle)

        ip.frame = NSMakeRect(x + 16, y + 40, w - 148, 28)
        ip.font = .monospacedSystemFont(ofSize: 12.5, weight: .regular)
        ip.placeholderString = "Ex.: 192.168.1.50 ou 100.x.y.z"
        ip.isEnabled = process == nil
        clientDoc.addSubview(ip)

        manualConnectButton.frame = NSMakeRect(x + w - 122, y + 39, 106, 30)
        manualConnectButton.title = process != nil ? "Ocupado" : "Conectar"
        manualConnectButton.bezelColor = ClientTheme.blue
        manualConnectButton.isEnabled = process == nil && !awaitingPermission
        clientDoc.addSubview(manualConnectButton)

        useHostPassword.frame = NSMakeRect(x + 16, y + 76, 260, 20)
        useHostPassword.isEnabled = process == nil
        clientDoc.addSubview(useHostPassword)

        if pwVisible {
            hostPasswordField.frame = NSMakeRect(x + 16, y + 102, w - 32, 26)
            hostPasswordField.font = .monospacedSystemFont(ofSize: 12.5, weight: .regular)
            hostPasswordField.placeholderString = "Senha permanente cadastrada no Host"
            hostPasswordField.isHidden = false
            hostPasswordField.isEnabled = process == nil
            clientDoc.addSubview(hostPasswordField)
        }
        y += manualH + 14

        // SECTION 4: Quick Profile Strip (Normal/Jogo + compact live summary + Ajustar)
        let stripCard = ClientSurface(frame: NSMakeRect(x, y, w, 82), fill: ClientTheme.card, border: ClientTheme.line, radius: 11)
        clientDoc.addSubview(stripCard)

        sessionModeControl.frame = NSMakeRect(x + 16, y + 14, 340, 28)
        clientDoc.addSubview(sessionModeControl)

        adjustVideoButton.frame = NSMakeRect(x + w - 118, y + 14, 102, 28)
        clientDoc.addSubview(adjustVideoButton)

        videoSummaryLabel.stringValue = clientVideoSummary()
        videoSummaryLabel.frame = NSMakeRect(x + 18, y + 50, w - 36, 18)
        videoSummaryLabel.font = .systemFont(ofSize: 11.5)
        videoSummaryLabel.textColor = ClientTheme.dim
        videoSummaryLabel.lineBreakMode = .byTruncatingTail
        clientDoc.addSubview(videoSummaryLabel)

        y += 100
        let totalH = max(clientScroll.bounds.height, y)
        clientDoc.frame = NSMakeRect(0, 0, Self.winW - 16, totalH)
    }

    private func buildClientSettingsLayout() {
        for sub in clientSettingsDoc.subviews { sub.removeFromSuperview() }
        layoutClientSettings()
    }

    private func layoutClientSettings() {
        for sub in clientSettingsDoc.subviews { sub.removeFromSuperview() }
        let x: CGFloat = 24
        let w: CGFloat = 576
        var y: CGFloat = 14

        // CARD 1: Tela e Monitor no Host (clean Artemis-style!)
        let isCustomRes = selectedResolutionOption().isCustom
        let card1H: CGFloat = isCustomRes ? 276 : 238
        let card1 = ClientSurface(frame: NSMakeRect(x, y, w, card1H), fill: ClientTheme.card, border: ClientTheme.line, radius: 10)
        clientSettingsDoc.addSubview(card1)

        func addLbl(_ text: String, frame: NSRect, size: CGFloat = 12, weight: NSFont.Weight = .regular, color: NSColor = ClientTheme.dim) {
            let l = NSTextField(labelWithString: text)
            l.frame = frame
            l.font = .systemFont(ofSize: size, weight: weight)
            l.textColor = color
            clientSettingsDoc.addSubview(l)
        }

        addLbl("Tela e Monitor no Host", frame: NSMakeRect(x + 18, y + 14, 300, 20), size: 13.5, weight: .semibold, color: ClientTheme.text)
        addLbl("Onde transmitir:", frame: NSMakeRect(x + 18, y + 48, 120, 18))
        displayTargetControl.frame = NSMakeRect(x + 142, y + 42, w - 160, 28)
        clientSettingsDoc.addSubview(displayTargetControl)

        displayTargetHint.frame = NSMakeRect(x + 142, y + 73, w - 160, 16)
        displayTargetHint.font = .systemFont(ofSize: 11)
        displayTargetHint.textColor = ClientTheme.dim
        clientSettingsDoc.addSubview(displayTargetHint)

        var cy = y + 98
        addLbl("Resolução:", frame: NSMakeRect(x + 18, cy + 4, 120, 18))
        resolutionPopup.frame = NSMakeRect(x + 142, cy, w - 160, 26)
        clientSettingsDoc.addSubview(resolutionPopup)
        cy += 34

        if isCustomRes {
            addLbl("Tamanho:", frame: NSMakeRect(x + 18, cy + 5, 120, 18))
            customWidthField.frame = NSMakeRect(x + 142, cy, 88, 26)
            customWidthField.placeholderString = "Largura"
            customWidthField.font = .monospacedDigitSystemFont(ofSize: 12.5, weight: .regular)
            clientSettingsDoc.addSubview(customWidthField)
            addLbl("×", frame: NSMakeRect(x + 236, cy + 5, 16, 18), size: 13, weight: .semibold, color: ClientTheme.dim)
            customHeightField.frame = NSMakeRect(x + 254, cy, 88, 26)
            customHeightField.placeholderString = "Altura"
            customHeightField.font = .monospacedDigitSystemFont(ofSize: 12.5, weight: .regular)
            clientSettingsDoc.addSubview(customHeightField)
            customAspectLabel.frame = NSMakeRect(x + 354, cy + 5, 190, 18)
            customAspectLabel.font = .systemFont(ofSize: 12, weight: .semibold)
            updateCustomAspectLabel()
            clientSettingsDoc.addSubview(customAspectLabel)
            cy += 36
        }

        addLbl("Escala (Artemis):", frame: NSMakeRect(x + 18, cy + 4, 120, 18))
        scaleSlider.frame = NSMakeRect(x + 142, cy + 3, 210, 22)
        clientSettingsDoc.addSubview(scaleSlider)
        scaleValueLabel.frame = NSMakeRect(x + 360, cy + 4, w - 378, 18)
        scaleValueLabel.font = .systemFont(ofSize: 11.5, weight: .medium)
        scaleValueLabel.textColor = ClientTheme.text
        clientSettingsDoc.addSubview(scaleValueLabel)
        cy += 34

        addLbl("Taxa de quadros:", frame: NSMakeRect(x + 18, cy + 4, 120, 18))
        fpsPopup.frame = NSMakeRect(x + 142, cy, 200, 26)
        clientSettingsDoc.addSubview(fpsPopup)
        customFpsField.frame = NSMakeRect(x + 352, cy, 80, 26)
        customFpsField.placeholderString = "Hz"
        customFpsField.font = .monospacedDigitSystemFont(ofSize: 12.5, weight: .regular)
        let fIdx = max(0, min(fpsOptions.count - 1, fpsPopup.indexOfSelectedItem))
        customFpsField.isHidden = fpsOptions[fIdx].value >= 0
        clientSettingsDoc.addSubview(customFpsField)
        cy += 34

        addLbl("Janela:", frame: NSMakeRect(x + 18, cy + 4, 120, 18))
        windowModeControl.frame = NSMakeRect(x + 142, cy - 2, w - 160, 28)
        clientSettingsDoc.addSubview(windowModeControl)
        y += card1H + 14

        // CARD 2: Qualidade, Codec e Fluidez
        let card2H: CGFloat = 178
        let card2 = ClientSurface(frame: NSMakeRect(x, y, w, card2H), fill: ClientTheme.card, border: ClientTheme.line, radius: 10)
        clientSettingsDoc.addSubview(card2)

        addLbl("Qualidade, Codec e Fluidez", frame: NSMakeRect(x + 18, y + 14, 300, 20), size: 13.5, weight: .semibold, color: ClientTheme.text)
        addLbl("Bitrate:", frame: NSMakeRect(x + 18, y + 48, 80, 18))
        autoBitrateOption.frame = NSMakeRect(x + 100, y + 46, 106, 22)
        clientSettingsDoc.addSubview(autoBitrateOption)
        bitrateSlider.frame = NSMakeRect(x + 210, y + 46, 172, 22)
        clientSettingsDoc.addSubview(bitrateSlider)
        bitrateValueLabel.frame = NSMakeRect(x + 388, y + 48, 108, 18)
        bitrateValueLabel.font = .systemFont(ofSize: 11.5, weight: .semibold)
        bitrateValueLabel.textColor = ClientTheme.text
        clientSettingsDoc.addSubview(bitrateValueLabel)
        bitrateResetButton.frame = NSMakeRect(x + 494, y + 43, 70, 26)
        bitrateResetButton.controlSize = .small
        bitrateResetButton.isHidden = autoBitrateOption.state == .on
        clientSettingsDoc.addSubview(bitrateResetButton)

        addLbl("Codec:", frame: NSMakeRect(x + 18, y + 84, 80, 18))
        codecPopup.frame = NSMakeRect(x + 100, y + 79, w - 118, 26)
        clientSettingsDoc.addSubview(codecPopup)

        yuv444Option.frame = NSMakeRect(x + 18, y + 114, 250, 22)
        hdrOption.frame = NSMakeRect(x + 286, y + 114, 260, 22)
        vsyncOption.frame = NSMakeRect(x + 18, y + 142, 250, 22)
        framePacingOption.frame = NSMakeRect(x + 286, y + 142, 276, 22)
        overlayOption.frame = NSMakeRect(x + 18, y + 170, 0, 0) // moved cleanly below when expanded
        for opt in [yuv444Option, hdrOption, vsyncOption, framePacingOption] {
            clientSettingsDoc.addSubview(opt)
        }
        // Give room for overlay checkbox cleanly
        card2.frame.size.height = 202
        overlayOption.frame = NSMakeRect(x + 18, y + 170, 380, 22)
        clientSettingsDoc.addSubview(overlayOption)
        y += 202 + 14

        // CARD 3: Áudio, Mouse e Periféricos (1 único controle de webcam!)
        let card3H: CGFloat = 272
        let card3 = ClientSurface(frame: NSMakeRect(x, y, w, card3H), fill: ClientTheme.card, border: ClientTheme.line, radius: 10)
        clientSettingsDoc.addSubview(card3)

        addLbl("Áudio, Mouse e Periféricos", frame: NSMakeRect(x + 18, y + 14, 300, 20), size: 13.5, weight: .semibold, color: ClientTheme.text)
        audioOption.frame = NSMakeRect(x + 18, y + 44, 230, 22)
        audioChannelsPopup.frame = NSMakeRect(x + 286, y + 41, w - 304, 26)
        audioFecOption.frame = NSMakeRect(x + 18, y + 72, 250, 22)
        micOption.frame = NSMakeRect(x + 286, y + 72, 250, 22)
        clientSettingsDoc.addSubview(audioOption)
        clientSettingsDoc.addSubview(audioChannelsPopup)
        clientSettingsDoc.addSubview(audioFecOption)
        clientSettingsDoc.addSubview(micOption)

        addLbl("Mouse:", frame: NSMakeRect(x + 18, y + 108, 80, 18))
        mouseModeControl.frame = NSMakeRect(x + 100, y + 102, w - 118, 28)
        clientSettingsDoc.addSubview(mouseModeControl)
        mouseModeHint.frame = NSMakeRect(x + 100, y + 132, w - 118, 16)
        mouseModeHint.font = .systemFont(ofSize: 10.5)
        mouseModeHint.textColor = ClientTheme.dim
        clientSettingsDoc.addSubview(mouseModeHint)

        addLbl("Atalhos:", frame: NSMakeRect(x + 18, y + 158, 80, 18))
        shortcutCaptureControl.frame = NSMakeRect(x + 100, y + 152, w - 118, 28)
        clientSettingsDoc.addSubview(shortcutCaptureControl)
        shortcutCaptureHint.frame = NSMakeRect(x + 100, y + 182, w - 252, 22)
        shortcutCaptureHint.font = .systemFont(ofSize: 10.5)
        shortcutCaptureHint.textColor = ClientTheme.dim
        clientSettingsDoc.addSubview(shortcutCaptureHint)
        shortcutAccessButton.frame = NSMakeRect(x + w - 144, y + 180, 126, 22)
        shortcutAccessButton.controlSize = .small
        clientSettingsDoc.addSubview(shortcutAccessButton)

        gamepadsOption.frame = NSMakeRect(x + 18, y + 210, 190, 22)
        rumbleOption.frame = NSMakeRect(x + 216, y + 210, 110, 22)
        clipboardOption.frame = NSMakeRect(x + 332, y + 210, 230, 22)
        clientSettingsDoc.addSubview(gamepadsOption)
        clientSettingsDoc.addSubview(rumbleOption)
        clientSettingsDoc.addSubview(clipboardOption)

        addLbl("Webcam:", frame: NSMakeRect(x + 18, y + 238, 80, 18))
        webcamPopup.frame = NSMakeRect(x + 100, y + 233, w - 118, 26)
        card3.frame.size.height = 272
        clientSettingsDoc.addSubview(webcamPopup)
        y += 272 + 14

        // CARD 4: Ferramentas (sem "Avançado (legado)"!)
        let toolsCard = ClientSurface(frame: NSMakeRect(x, y, w, 58), fill: ClientTheme.card, border: ClientTheme.line, radius: 10)
        clientSettingsDoc.addSubview(toolsCard)
        diagnostics.button.frame = NSMakeRect(x + 18, y + 14, 176, 30)
        clientSettingsDoc.addSubview(diagnostics.button)
        benchmarkButton.frame = NSMakeRect(x + 206, y + 14, 196, 30)
        clientSettingsDoc.addSubview(benchmarkButton)
        y += 78

        clientSettingsDoc.frame = NSMakeRect(0, 0, Self.winW - 16, max(settingsScroll.bounds.height, y))
    }

    private func refreshChrome() {
        guard uiBuilt else { return }

        // Host tab badge
        let hostLabel = hostPanel.hasPendingRequest ? "● PIN" : (hostPanel.hasMissingPermissions ? "⚠ Host" : (hostPanel.isSharing ? "● Host" : "Host"))
        tabs.setLabel(hostLabel, forSegment: 1)

        // Display target helper text
        switch selectedDisplayTargetKey() {
        case "virtual":
            displayTargetHint.stringValue = "Cria um monitor virtual isolado no Host com a resolução acima (não mexe na tela física)."
        case "host_match":
            displayTargetHint.stringValue = "Ajusta temporariamente o monitor físico do Host (Windows) e restaura ao sair."
        default:
            displayTargetHint.stringValue = "Usa o monitor físico atual do Host e faz escala automática se necessário."
        }

        // Scale output label
        let scalePct = Int((scaleSlider.doubleValue / 5.0).rounded()) * 5
        let eff = effectiveResolution()
        if eff.w == 0 {
            scaleValueLabel.stringValue = "\(scalePct)% · Segue resolução do Host"
        } else {
            scaleValueLabel.stringValue = "\(scalePct)% · Saída: \(eff.w)×\(eff.h) (\(eff.ar))"
        }

        // Bitrate label
        let recKbps = recommendedBitrateKbps()
        let activeKbps = autoBitrateOption.state == .on ? recKbps : manualBitrateKbps
        bitrateValueLabel.stringValue = autoBitrateOption.state == .on ? "Auto (\(formatMbps(activeKbps)))" : formatMbps(activeKbps)
        bitrateResetButton.isHidden = autoBitrateOption.state == .on

        videoSummaryLabel.stringValue = clientVideoSummary()

        let scKey = selectedShortcutCaptureKey()
        let needAx = scKey != "never" && !accessibilityGranted()
        shortcutAccessButton.isHidden = !needAx
        if scKey == "never" {
            shortcutCaptureHint.stringValue = "Atalhos do sistema ficam no Mac (Ctrl+Alt+Shift+K alterna)."
            shortcutCaptureHint.textColor = ClientTheme.dim
        } else if needAx {
            shortcutCaptureHint.stringValue = "Atalhos do Mac já ativos; Acessibilidade ajuda com apps como AltTab."
            shortcutCaptureHint.textColor = ClientTheme.dim
        } else if scKey == "always" {
            shortcutCaptureHint.stringValue = "Passa Cmd+Tab, Spotlight e atalhos ao host (K alterna; Z pausa)."
            shortcutCaptureHint.textColor = ClientTheme.dim
        } else {
            shortcutCaptureHint.stringValue = "Atalhos passam ao host em tela cheia (Ctrl+Alt+Shift+K alterna)."
            shortcutCaptureHint.textColor = ClientTheme.dim
        }

        rebuildClientHome()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        window.title = "Stream"
        window.isReleasedWhenClosed = false
        guard let root = window.contentView else { return }

        localAddresses = detectLocalAddresses()
        let canvas = ClientSurface(frame: root.bounds, fill: ClientTheme.canvas)
        root.addSubview(canvas)

        // Top navigation bar
        let topBar = ClientSurface(frame: NSMakeRect(0, Self.winH - Self.topBarH, Self.winW, Self.topBarH), fill: ClientTheme.card)
        let topLine = ClientSurface(frame: NSMakeRect(0, Self.winH - Self.topBarH, Self.winW, 1), fill: ClientTheme.line)
        root.addSubview(topBar)
        root.addSubview(topLine)

        let brandIcon = NSImageView(frame: NSMakeRect(20, Self.winH - 37, 20, 20))
        brandIcon.image = NSImage(systemSymbolName: "desktopcomputer", accessibilityDescription: "Stream")
        brandIcon.contentTintColor = ClientTheme.blue
        root.addSubview(brandIcon)

        let brand = NSTextField(labelWithString: "Stream")
        brand.frame = NSMakeRect(46, Self.winH - 39, 80, 24)
        brand.font = .systemFont(ofSize: 16, weight: .semibold)
        brand.textColor = ClientTheme.text
        root.addSubview(brand)

        tabs.frame = NSMakeRect(216, Self.winH - 41, 208, 28)
        tabs.selectedSegment = 0
        tabs.target = self
        tabs.action = #selector(switchTab)
        root.addSubview(tabs)

        settingsButton.frame = NSMakeRect(Self.winW - 126, Self.winH - 41, 108, 28)
        settingsButton.target = self
        settingsButton.action = #selector(toggleSettings)
        root.addSubview(settingsButton)

        // Wire controls
        ip.delegate = self
        ip.target = self
        ip.action = #selector(connectManual)
        useHostPassword.target = self
        useHostPassword.action = #selector(toggleUseHostPassword)
        hostPasswordField.target = self
        hostPasswordField.action = #selector(connectManual)
        manualConnectButton.target = self
        manualConnectButton.action = #selector(connectManual)
        scanButton.target = self
        scanButton.action = #selector(scanNow)
        sessionActionButton.target = self
        sessionActionButton.action = #selector(sessionBannerAction)
        hostPinBannerBtn.target = self
        hostPinBannerBtn.action = #selector(jumpToHostPin)
        sessionModeControl.target = self
        sessionModeControl.action = #selector(sessionModeChanged)
        adjustVideoButton.target = self
        adjustVideoButton.action = #selector(openClientSettings)

        displayTargetControl.target = self; displayTargetControl.action = #selector(optionChanged)
        resolutionPopup.target = self; resolutionPopup.action = #selector(optionChanged)
        customWidthField.delegate = self
        customHeightField.delegate = self
        scaleSlider.target = self; scaleSlider.action = #selector(scaleSliderChanged)
        fpsPopup.target = self; fpsPopup.action = #selector(optionChanged)
        customFpsField.delegate = self
        windowModeControl.target = self; windowModeControl.action = #selector(optionChanged)

        autoBitrateOption.target = self; autoBitrateOption.action = #selector(optionChanged)
        bitrateSlider.target = self; bitrateSlider.action = #selector(bitrateSliderChanged)
        bitrateResetButton.target = self; bitrateResetButton.action = #selector(resetBitrateToDefault)
        codecPopup.target = self; codecPopup.action = #selector(optionChanged)
        yuv444Option.target = self; yuv444Option.action = #selector(optionChanged)
        hdrOption.target = self; hdrOption.action = #selector(optionChanged)
        vsyncOption.target = self; vsyncOption.action = #selector(optionChanged)
        framePacingOption.target = self; framePacingOption.action = #selector(optionChanged)
        overlayOption.target = self; overlayOption.action = #selector(optionChanged)

        audioOption.target = self; audioOption.action = #selector(optionChanged)
        audioChannelsPopup.target = self; audioChannelsPopup.action = #selector(optionChanged)
        audioFecOption.target = self; audioFecOption.action = #selector(optionChanged)
        micOption.target = self; micOption.action = #selector(authorizeMic(_:))
        mouseModeControl.target = self; mouseModeControl.action = #selector(optionChanged)
        shortcutCaptureControl.target = self; shortcutCaptureControl.action = #selector(optionChanged)
        shortcutAccessButton.target = self; shortcutAccessButton.action = #selector(openClientAccessibility)
        gamepadsOption.target = self; gamepadsOption.action = #selector(optionChanged)
        rumbleOption.target = self; rumbleOption.action = #selector(optionChanged)
        clipboardOption.target = self; clipboardOption.action = #selector(optionChanged)
        webcamPopup.target = self; webcamPopup.action = #selector(webcamModeChanged)
        benchmarkButton.target = self; benchmarkButton.action = #selector(openBenchmark)

        comparison.isHidden = true

        // Client Home scroll container
        clientScroll.frame = NSMakeRect(0, 0, Self.winW, Self.winH - Self.topBarH)
        clientScroll.drawsBackground = false
        clientScroll.hasVerticalScroller = true
        clientScroll.autohidesScrollers = true
        clientScroll.documentView = clientDoc
        root.addSubview(clientScroll)

        // Host Tab container
        hostView.frame = NSMakeRect(0, 0, Self.winW, Self.winH - Self.topBarH)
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

        // Unified Settings Screen with explicit [ Cliente | Host ] switcher
        settingsContainer.frame = NSMakeRect(0, 0, Self.winW, Self.winH - Self.topBarH)
        let subHeader = ClientSurface(frame: NSMakeRect(0, Self.winH - Self.topBarH - 52, Self.winW, 52), fill: ClientTheme.card)
        let subLine = ClientSurface(frame: NSMakeRect(0, Self.winH - Self.topBarH - 52, Self.winW, 1), fill: ClientTheme.line)
        settingsContainer.addSubview(subHeader)
        settingsContainer.addSubview(subLine)

        let sTitle = NSTextField(labelWithString: "Configurações")
        sTitle.frame = NSMakeRect(24, Self.winH - Self.topBarH - 36, 150, 22)
        sTitle.font = .systemFont(ofSize: 16, weight: .semibold)
        sTitle.textColor = ClientTheme.text
        settingsContainer.addSubview(sTitle)

        settingsScopeTabs.frame = NSMakeRect(Self.winW - 260, Self.winH - Self.topBarH - 40, 236, 28)
        settingsScopeTabs.selectedSegment = 0
        settingsScopeTabs.target = self
        settingsScopeTabs.action = #selector(switchSettingsScope)
        settingsContainer.addSubview(settingsScopeTabs)

        settingsScroll.frame = NSMakeRect(0, 0, Self.winW, Self.winH - Self.topBarH - 52)
        settingsScroll.drawsBackground = false
        settingsScroll.hasVerticalScroller = true
        settingsScroll.autohidesScrollers = true
        settingsContainer.addSubview(settingsScroll)

        if !hostSettingsEmbedded {
            hostSettingsEmbedded = true
            let hv = hostPanel.makeSettingsView()
            hv.frame = NSMakeRect(32, 16, 560, 496)
            hostSettingsDoc.addSubview(hv)
        }

        settingsContainer.isHidden = true
        root.addSubview(settingsContainer)

        loadPersistedClientSettings()
        ip.stringValue = defaults.string(forKey: "ip") ?? savedDevices.devices.first?.address ?? ""
        uiBuilt = true
        syncComboBox()
        buildClientSettingsLayout()
        settingsScroll.documentView = clientSettingsDoc
        refreshChrome()

        Timer.scheduledTimer(withTimeInterval: 0.35, repeats: true) { [weak self] _ in self?.pollText() }

        hostPanel.prepare()
        hostPanel.startListeningIfIdle()

        scan()
        Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in self?.scan() }
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func scan() {
        guard process == nil, !scanning else { return }
        scanning = true
        let savedEndpoints = savedDevices.devices.map(\.endpoint)
        let exe = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")

        let group = DispatchGroup()
        var foundLines: [String] = []
        var probedStates: [HostProbeState] = []

        group.enter()
        let p = Process(), output = Pipe()
        p.executableURL = exe
        p.arguments = ["nearby-info"]
        p.standardOutput = output
        do {
            try p.run()
            DispatchQueue.global().async {
                let data = output.fileHandleForReading.readDataToEndOfFile()
                p.waitUntilExit()
                foundLines = String(decoding: data, as: UTF8.self).split(separator: "\n").map(String.init)
                group.leave()
            }
        } catch {
            group.leave()
        }

        if !savedEndpoints.isEmpty {
            probing = true
            group.enter()
            let pp = Process(), pout = Pipe()
            pp.executableURL = exe
            pp.arguments = ["probe-hosts"] + savedEndpoints
            pp.standardOutput = pout
            do {
                try pp.run()
                DispatchQueue.global().async {
                    let data = pout.fileHandleForReading.readDataToEndOfFile()
                    pp.waitUntilExit()
                    if pp.terminationStatus == 0,
                       let decoded = try? JSONDecoder().decode([HostProbeState].self, from: data) {
                        probedStates = decoded
                    }
                    group.leave()
                }
            } catch {
                group.leave()
            }
        }

        group.notify(queue: .main) {
            self.scanning = false
            self.probing = false
            self.initialProbeDone = true
            guard self.process == nil else { return }

            self.applyNearbyInfoLines(foundLines)

            for item in probedStates {
                self.deviceStatuses[item.endpoint] = item
                if item.online && !item.name.isEmpty,
                   let idx = self.savedDevices.devices.firstIndex(where: { $0.endpoint == item.endpoint }),
                   self.savedDevices.devices[idx].name.isEmpty {
                    self.savedDevices.rename(endpoint: item.endpoint, name: item.name)
                }
            }

            self.syncComboBox()
            self.refreshChrome()
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
    func applicationWillTerminate(_ notification: Notification) {
        hostPanel.stop()
        if let p = process, p.isRunning { p.terminate() }
    }

    func show(_ message: String, error: Bool = false) {
        comparison.isHidden = true
        lastStatusMessage = message
        lastStatusIsError = error
        status.textColor = error ? ClientTheme.danger : ClientTheme.text
        status.stringValue = message
        refreshChrome()
    }

    func sessionEnvironment() -> [String: String] {
        ensurePopupsPopulated()
        let eff = effectiveResolution()
        let fps = selectedFps()
        let brKbps = autoBitrateOption.state == .on ? 0 : manualBitrateKbps
        let cIdx = max(0, min(Self.codecOptions.count - 1, codecPopup.indexOfSelectedItem))
        let codecKey = Self.codecOptions[cIdx].key
        let dtKey = selectedDisplayTargetKey()
        let camKey = selectedWebcamModeKey()
        let hevcSupported = VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)
        var acceptList = ["h264"]
        if codecKey != "h264" && hevcSupported {
            acceptList.append("hevc")
            if hdrOption.state == .on { acceptList.append("10bit") }
        }
        if codecKey == "av1" {
            acceptList.append("av1")
        }
        let mouseKey = mouseModeControl.selectedSegment == 1 ? "relative" : "absolute"
        let fsOn = windowModeControl.selectedSegment == 1
        return [
            "PATH": "/opt/homebrew/bin:/usr/bin:/bin",
            "STREAM_NATIVE": "1",
            "STREAM_ACCEPT": acceptList.joined(separator: ","),
            "STREAM_PAD": "0",
            "STREAM_VIRTUAL_PAD": gamepadsOption.state == .on ? "1" : "0",
            "STREAM_RUMBLE": rumbleOption.state == .on ? "1" : "0",
            "STREAM_MOUSE": mouseKey,
            "STREAM_CAPTURE_SYS_KEYS": selectedShortcutCaptureKey(),
            "STREAM_LISTEN": audioOption.state == .on ? "1" : "0",
            "STREAM_MIC": micOption.state == .on ? "1" : "0",
            "STREAM_SURROUND": selectedAudioChannelsKey() == "5.1" ? "1" : "0",
            "STREAM_NEARBY_EXTRAS": "1",
            "STREAM_CLIPBOARD": clipboardOption.state == .on ? "1" : "0",
            "STREAM_CAMERA_APPS": camKey == "obs" ? "1" : "0",
            "STREAM_PREVIEW": camKey == "preview" ? "1" : "0",
            "STREAM_SELECTED_SCREEN": "0",
            "STREAM_OVERLAY": overlayOption.state == .on ? "1" : "0",
            "STREAM_VSYNC": vsyncOption.state == .on ? "1" : "0",
            "STREAM_FRAME_PACING": framePacingOption.state == .on ? "1" : "0",
            "STREAM_FULLSCREEN": fsOn ? "1" : "0",
            "STREAM_SESSION_MODE": sessionModeControl.selectedSegment == 1 ? "game" : "desktop",
            "STREAM_CLIENT_PROFILE": "1",
            "STREAM_CLIENT_WIDTH": String(eff.w),
            "STREAM_CLIENT_HEIGHT": String(eff.h),
            "STREAM_CLIENT_FPS": String(fps),
            "STREAM_CLIENT_KBPS": String(brKbps),
            "STREAM_CLIENT_CODEC": codecKey,
            "STREAM_CLIENT_HDR": hdrOption.state == .on ? "1" : "0",
            "STREAM_CLIENT_ADAPT": brKbps == 0 ? "1" : "0",
            "STREAM_CLIENT_MATCH_DISPLAY": dtKey == "host_match" ? "1" : "0",
            "STREAM_CLIENT_VIRTUAL_DISPLAY": dtKey == "virtual" ? "1" : "0",
            "STREAM_CLIENT_YUV444": yuv444Option.state == .on ? "1" : "0",
            "STREAM_CLIENT_GAME_MODE": sessionModeControl.selectedSegment == 1 ? "1" : "0",
            "STREAM_CLIENT_AUDIO_FEC": audioFecOption.state == .on ? "1" : "0"
        ]
    }

    @objc func connect() {
        if let p = process {
            if p.isRunning { p.terminate() }
            stopExtras()
            stage = "cancelled"
            refreshChrome()
            return
        }
        guard !awaitingPermission else { return }
        let host = ip.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let destination = StreamAddress(host), destination.isLocal else {
            show("Use IPv4 ou IPv6 local sem a porta, como 192.168.1.10 ou 100.x.y.z.", error: true)
            ip.selectText(nil)
            return
        }
        var password: String?
        if useHostPassword.state == .on {
            guard let pw = Self.sanitizedHostPassword(hostPasswordField.stringValue) else {
                show("Digite a senha permanente do host (4 a 128 caracteres).", error: true)
                hostPasswordField.selectText(nil)
                return
            }
            password = pw
        }

        if startConnection(host: host, destination: destination, password: password), password != nil {
            hostPasswordField.stringValue = ""
        }
    }

    private func startConnection(host: String, destination: StreamAddress, password: String?) -> Bool {
        let p = Process(), input = Pipe(), output = Pipe(), errPipe = Pipe()
        p.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
        p.arguments = launchArguments(endpoint: destination.endpoint, record: destination.record, usePassword: password != nil)
        p.environment = ProcessInfo.processInfo.environment.merging(sessionEnvironment()) { _, new in new }
        p.standardInput = input
        p.standardOutput = output
        p.standardError = errPipe
        do { try p.run() } catch {
            show("Falha ao iniciar o cliente. " + error.localizedDescription, error: true)
            return false
        }
        savePersistedClientSettings()
        clearRetry()
        peerCertificate = nil
        process = p
        activeEndpoint = destination.endpoint
        notes.removeAll()
        detail.stringValue = ""
        lastErrorLine = ""
        nearbyEndpoint = destination.endpoint
        pipe = input.fileHandleForWriting
        stage = ""
        unsaved = false
        show("Conectando a \(host)…")
        let initialData = password.map { Data(($0 + "\n").utf8) }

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
            if let initialData {
                try? input.fileHandleForWriting.write(contentsOf: initialData)
            }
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
        return true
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
            show("Digite este PIN no aplicativo do Host para parear.")
            comparison.stringValue = Self.formatPIN(pin)
            comparison.isHidden = false
            refreshChrome()
            return
        }
        switch event {
        case "mouse-only": note("Visualização ou mouse limitado pelo host."); return
        case "desktop": note("Controle completo • Ctrl+Alt+Shift+Q para sair"); return
        case "paired":
            comparison.isHidden = true
            useHostPassword.state = .off
            hostPasswordField.isHidden = true
            show("Pareado! Abrindo sessão…")
        case "revoked": show("Acesso revogado no host. Iniciando novo pareamento…")
        case "pin-wrong": show("PIN incorreto. Tente novamente.", error: true)
        case "pin-denied": show("Pedido recusado no Host.", error: true)
        case "password-wrong": show("Senha permanente incorreta.", error: true)
        case "password-disabled": show("Este host não tem senha permanente configurada. Conecte usando PIN.", error: true)
        case "host-display-unavailable": show("O Host não encontrou um monitor ativo para transmitir.", error: true)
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
            comparison.isHidden = true
            if !unsaved {
                if let saved = savedDevices.remember(address: ip.stringValue, fingerprint: peerCertificate, manualRecord: nil),
                   saved.name.isEmpty,
                   let knownName = discoveredNames[ip.stringValue] ?? deviceStatuses[saved.endpoint]?.name,
                   !knownName.isEmpty {
                    savedDevices.rename(endpoint: saved.endpoint, name: knownName)
                }
                syncComboBox()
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
        activeEndpoint = nil
        stopExtras()
        process = nil
        comparison.isHidden = true
        if stage == "cancelled" { show("Conexão encerrada."); return }
        if success {
            lastStatusMessage = ""
            lastStatusIsError = false
            refreshChrome()
            return
        }
        if stage == "connected", !unsaved, let failedEndpoint, let certificate,
           StreamAddress(ip.stringValue)?.endpoint == failedEndpoint {
            retry = (failedEndpoint, certificate, false)
            show("Sessão interrompida em \(ip.stringValue). Clique em Reconectar.", error: true)
            return
        }
        let message: String
        switch stage {
        case "pin-wrong": message = "PIN incorreto. Clique em Conectar para tentar novamente."
        case "pin-denied": message = "Pedido recusado no Host."
        case "password-wrong": message = "Senha permanente incorreta."
        case "password-disabled": message = "Este host não tem senha permanente cadastrada. Conecte usando PIN."
        case "host-display-unavailable": message = "O Host não encontrou um monitor ativo para transmitir."
        case "looking": message = "Não encontrei o Host. Verifique se o aplicativo está aberto no outro computador e o IP está correto."
        case "connecting": message = "Sem resposta de \(ip.stringValue). Confira o IP e a rede."
        case "certificate": message = "O certificado do host mudou. Tente conectar novamente."
        case "auth": message = "Falha na autenticação. Confira as permissões no Host."
        case "authenticated": message = "Pareamento aceito, mas não foi possível iniciar a captura ou o player. Confira as permissões no Host."
        case "negotiating": message = "O Host recusou os recursos extras solicitados na negociação."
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
