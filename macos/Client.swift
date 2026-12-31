import Cocoa
import ServiceManagement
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
main.addItem(withTitle: "Configurações…", action: #selector(Client.showSettings), keyEquivalent: ",")
main.addItem(withTitle: "Permissões deste Mac…", action: #selector(Client.showPermissionGuide), keyEquivalent: "")
main.addItem(.separator())
main.addItem(withTitle: "Sair do Stream", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
let fileMenu = NSMenu(title: "Arquivo")
menu.addItem(withTitle: "Arquivo", action: nil, keyEquivalent: "").submenu = fileMenu
fileMenu.addItem(withTitle: "Fechar janela", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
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
    let missing_permissions: [String]?

    init(
        endpoint: String,
        online: Bool,
        busy: Bool,
        name: String,
        has_password: Bool,
        virtual_display: Bool,
        rtt_ms: Int?,
        missing_permissions: [String]? = nil
    ) {
        self.endpoint = endpoint
        self.online = online
        self.busy = busy
        self.name = name
        self.has_password = has_password
        self.virtual_display = virtual_display
        self.rtt_ms = rtt_ms
        self.missing_permissions = missing_permissions
    }
}

struct ClientFeedback: Equatable {
    enum Kind: Equatable { case error, warning }
    enum Action: Equatable {
        case retry
        case pairAgain
        case openLocalNetworkSettings
        case fallbackH264
        case openLogs
    }
    let kind: Kind
    let code: String
    let title: String
    let guidance: String
    var technicalDetail: String
    let primaryAction: Action?
    let secondaryAction: Action?
}

class Client: NSObject, NSApplicationDelegate, NSComboBoxDelegate, NSTextFieldDelegate, NSMenuDelegate {
    var nearbyEndpoint: String?
    var activeEndpoint: String?
    var peerCertificate: String?
    var peerCard: String?
    private(set) var retry: (endpoint: String, certificate: String, requireScreen: Bool)?
    var retryEndpoint: String? { retry?.endpoint }
    var defaults = UserDefaults.standard { didSet { profiles = ProfileStore(defaults: defaults) } }
    lazy var profiles = ProfileStore(defaults: defaults)
    var localAddresses: Set<String> = []
    var discoveredNames: [String: String] = [:]
    var discoveredHasPassword: [String: Bool] = [:]
    var discoveredViaTailscale: [String: Bool] = [:]
    var discoveredMissingPermissions: [String: [String]] = [:]
    var deviceStatuses: [String: HostProbeState] = [:]
    var probing = false
    var initialProbeDone = false
    var av1HardwareDecodeSupported: () -> Bool = { VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1) }
    var openSettingsURL: (URL) -> Bool = { NSWorkspace.shared.open($0) }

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
        contentRect: NSRect(origin: .zero, size: Layout.window),
        styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
        backing: .buffered,
        defer: false
    )
    private(set) var statusItem: NSStatusItem?
    private let loginItem = NSMenuItem()
    var loginStatus: () -> SMAppService.Status = { SMAppService.mainApp.status }
    var setLoginEnabled: (Bool) throws -> Void = { enabled in
        if enabled { try SMAppService.mainApp.register() }
        else { try SMAppService.mainApp.unregister() }
    }
    var openLoginSettings: () -> Void = { SMAppService.openSystemSettingsLoginItems() }
    var reportLoginError: (Error) -> Void = { error in
        let alert = NSAlert()
        alert.messageText = "Não foi possível alterar o início automático do Stream."
        alert.informativeText = error.localizedDescription
        NSApp.activate(ignoringOtherApps: true)
        alert.runModal()
    }
    let permissionGuide = PermissionGuide()
    let hostPanel = HostPanel()
    let diagnostics = Diagnostics()
    var savedDevices = SavedDeviceStore()
    var discoveredHosts = [String]()
    @objc func share() { hostPanel.open() }

    // Moldura e páginas (montadas em ClientViews.swift)
    var section = AppSection.client
    var settingsScope = 0 // 0 = Cliente, 1 = Host
    var settingsCategory = 0
    var settingsSignature = ""
    let shell = ShellView(frame: NSRect(origin: .zero, size: Layout.window))
    var sidebar: Sidebar?
    var topBar: TopBar?
    var themeButton: Btn?
    var logsPage: LogsPage?
    var palette: CommandPalette?
    var keyMonitor: Any?
    var pinSheet: NSPanel?
    var pinSheetCode = ""
    var dismissedPin = ""
    var openDetails = Set<String>()
    var copiedKey: String?
    let clientScroll = NSScrollView(frame: NSRect(origin: .zero, size: Layout.body))
    let clientDoc = FlippedView(frame: NSRect(origin: .zero, size: Layout.body))
    let mainColumn = FlippedView(frame: .zero)
    let manualConnectCard = UI.card(.zero)
    let quickProfileCard = UI.card(.zero)
    var homeContainersMounted = false
    let manualTitleLabel = UI.label("Conectar por IP", 13, .semibold)
    let profileTitleLabel = UI.label("Perfil rápido", 13, .semibold)
    let recentLabel = UI.label("Recentes", 11.5, .regular, Theme.muted.color)
    var recentChips: [NSButton] = []
    let hostScroll = NSScrollView(frame: .zero)
    let sessionScroll = NSScrollView(frame: .zero)
    let sessionDoc = FlippedView(frame: .zero)
    let settingsContainer = FlippedView(frame: .zero)
    let settingsRail = FlippedView(frame: .zero)
    let settingsScroll = NSScrollView(frame: .zero)
    let settingsScopeTabs = Segmented(["Cliente", "Host"])
    let clientSettingsDoc = FlippedView(frame: .zero)
    let hostSettingsDoc = FlippedView(frame: .zero)
    let logsScroll = NSScrollView(frame: .zero)

    // Client controls
    let ip = NSComboBox(frame: .zero)
    let useHostPassword = NSButton(checkboxWithTitle: "Usar senha permanente", target: nil, action: nil)
    let hostPasswordField: NSSecureTextField = SecureInput(frame: .zero)
    let manualConnectButton = Btn("Conectar", .primary)
    let scanButton = Btn("Atualizar", .ghost, .small, symbol: "arrow.clockwise")
    let comparison = NSTextField(labelWithString: "")
    let status = NSTextField(wrappingLabelWithString: "")
    let detail = NSTextField(wrappingLabelWithString: "")
    var connectionStartedAt: Date?
    var connectionTickTimer: Timer?
    var elapsedText = "0s"
    var openedFullscreen: Bool?
    let elapsedLabels = NSHashTable<NSTextField>.weakObjects()

    // Mode & summary
    let sessionModeControl = Segmented(["Imagem", "Menos atraso"])
    let sessionModeHint = NSTextField(wrappingLabelWithString: "")
    let profilePopup: NSPopUpButton = Popup()
    let newProfileButton = Btn("Criar perfil", .ghost, .small, symbol: "plus")
    let profileNote = UI.wrapping("", 11.5, .medium, Theme.warn.color)
    var profileViews: [NSView] = []
    var profileSignature = ""
    var sessionProfile: String?
    let videoSummaryLabel = UI.wrapping("", 11.5, .regular, Theme.muted.color)
    let adjustVideoButton = Btn("Ajustar ⚙", .ghost, .small)

    // Settings → Cliente controls
    let displayTargetControl = Segmented(["Monitor do Host", "Ajustar monitor", "Monitor Virtual"])
    let displayTargetHint = NSTextField(wrappingLabelWithString: "")
    let resolutionPopup: NSPopUpButton = Popup()
    let customWidthField: NSTextField = InputField(frame: .zero)
    let customHeightField: NSTextField = InputField(frame: .zero)
    let customAspectLabel = UI.label("→ 16:9", 12, .semibold)
    let scaleSlider = NSSlider(value: 100, minValue: 50, maxValue: 200, target: nil, action: nil)
    let scaleNumberField: NSTextField = InputField(frame: .zero)
    let scaleResetButton = Btn("Padrão", .ghost, .small, symbol: "arrow.counterclockwise")
    let scaleValueLabel = NSTextField(wrappingLabelWithString: "100%")
    let fpsPopup = NSPopUpButton() // guarda o valor; a tela usa o controle deslizante
    let fpsSlider = NSSlider(value: 60, minValue: 30, maxValue: 500, target: nil, action: nil)
    let customFpsField: NSTextField = InputField(frame: .zero)
    let fpsResetButton = Btn("Padrão", .ghost, .small, symbol: "arrow.counterclockwise")
    let windowModeControl = Segmented(["Janela", "Tela cheia sem bordas"])

    let autoBitrateOption: NSButton = Switch("Bitrate automático")
    let bitrateSlider = NSSlider(value: 20, minValue: 0.5, maxValue: 500, target: nil, action: nil)
    let bitrateNumberField: NSTextField = InputField(frame: .zero)
    let bitrateValueLabel = NSTextField(wrappingLabelWithString: "")
    let fixedRateOption: NSButton = Switch("Taxa fixa")
    let bitrateResetButton = Btn("Padrão", .ghost, .small, symbol: "arrow.counterclockwise")
    let codecPopup: NSPopUpButton = Popup()
    let yuv444Option: NSButton = Switch("Texto nítido (YUV 4:4:4)")
    let hdrOption: NSButton = Switch("10 bits")
    let vsyncOption: NSButton = Switch("V-Sync (evita tearing)")
    let framePacingOption: NSButton = Switch("Suavização de quadros (Frame Pacing)")
    let overlayOption: NSButton = Switch("Overlay de estatísticas")

    let audioOption: NSButton = Switch("Ouvir som do computador")
    let muteHostOption: NSButton = Switch("Tocar só neste Mac")
    let onlyVirtualOption: NSButton = Switch("Apagar as outras telas")
    let audioChannelsPopup: NSPopUpButton = Popup()
    let micOption: NSButton = Switch("Enviar microfone")
    let mouseModeControl = Segmented(["Automático", "Desktop", "Jogo"])
    static let mouseModes = ["auto", "absolute", "relative"]
    let mouseModeHint = NSTextField(wrappingLabelWithString: "")
    let rawMouseOption: NSButton = Switch("Mouse sem aceleração do macOS")
    let shortcutCaptureControl = Segmented(["Nunca", "Tela cheia", "Sempre"])
    let commandAsControlOption: NSButton = Switch("Command funciona como Control")
    let macShortcutsOption: NSButton = Switch("Atalhos de texto do Mac")
    let shortcutCaptureHint = NSTextField(wrappingLabelWithString: "")
    let shortcutAccessButton = Btn("Acessibilidade →", .normal, .small)
    let gamepadsOption: NSButton = Switch("Controles Xbox (até 4)")
    let rumbleOption: NSButton = Switch("Vibração")
    let clipboardOption: NSButton = Switch("Clipboard (texto, imagens, arquivos)")
    let webcamPopup: NSPopUpButton = Popup()
    let benchmarkButton = Btn("Abrir benchmark", .normal, .small)
    let debugLogsOption: NSButton = Switch("Modo Debug")
    let copyLastErrorButton = Btn("Copiar último erro", .normal, .small, symbol: "doc.on.doc")

    // Runtime state
    var awaitingPermission = false
    var uiBuilt = false
    var scanning = false
    var lastScanAt: Date?
    var scanWasVisible = true
    var sessionAddress: StreamAddress?
    var relayed = false
    var relayTimer: Timer?
    var process: Process?
    var stage = ""
    var lastErrorLine = ""
    private(set) var activeFeedback: ClientFeedback?
    private(set) var activeWarning: ClientFeedback?
    private(set) var lastErrorSummary = ""
    var unsaved = false
    var preview: Preview?
    var pipe: FileHandle?
    var previous = 0
    var syncText = false
    var notes = [String]()
    var customWidthVal = 1920
    var customHeightVal = 1080
    var customFpsVal = 60
    var manualBitrateKbps = 20000
    var lastStatusMessage = ""
    var lastStatusIsError = false

    func localComputerName() -> String {
        if let name = Host.current().localizedName?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty {
            return String(name.prefix(48))
        }
        return "Mac"
    }

    func detectLocalAddresses() -> Set<String> {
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
        var missingMap: [String: [String]] = [:]
        for line in lines {
            let cols = line.split(separator: "\t", maxSplits: 6, omittingEmptySubsequences: false)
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
            if cols.count > 6 {
                let rawPerms = String(cols[6]).trimmingCharacters(in: .whitespacesAndNewlines)
                let perms = rawPerms.split(separator: ",").map { String($0).trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                if !perms.isEmpty {
                    missingMap[hostIP] = perms
                }
            }
        }
        discoveredMissingPermissions = missingMap
        discoveredHosts = hosts
    }

    func missingPermissions(forHost host: String, endpoint: String? = nil) -> [String] {
        if let ep = endpoint, let probed = deviceStatuses[ep]?.missing_permissions, !probed.isEmpty {
            return probed
        }
        if let disc = discoveredMissingPermissions[host], !disc.isEmpty {
            return disc
        }
        return []
    }

    static func missingPermissionsTooltip(_ missing: [String]) -> String {
        let names = missing.map { item -> String in
            switch item {
            case "screen_recording": return "Gravação de Tela"
            case "accessibility": return "Acessibilidade"
            default: return item
            }
        }
        return "Permissão pendente no Host: " + names.joined(separator: ", ")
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
        if let field = notification.object as? NSTextField,
           field === customFpsField || field === scaleNumberField || field === bitrateNumberField {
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
            guard let value = Int(field.stringValue.trimmingCharacters(in: .whitespaces)), value != selectedFps() else {
                field.stringValue = String(selectedFps())
                return
            }
            applyFps(value)
            field.stringValue = String(selectedFps())
        } else if field === scaleNumberField {
            let current = Int((scaleSlider.doubleValue / 5.0).rounded()) * 5
            guard let value = Int(field.stringValue.trimmingCharacters(in: .whitespaces)), value != current else {
                field.stringValue = String(current)
                return
            }
            applyScale(value)
            field.stringValue = String(Int((scaleSlider.doubleValue / 5.0).rounded()) * 5)
        } else if field === bitrateNumberField {
            let shown = mbpsText(autoBitrateOption.state == .on ? recommendedBitrateKbps() : manualBitrateKbps)
            let typed = field.stringValue.trimmingCharacters(in: .whitespaces)
            guard typed != shown, let value = Double(typed.replacingOccurrences(of: ",", with: ".")) else {
                field.stringValue = shown
                return
            }
            applyBitrate(mbps: value)
            field.stringValue = mbpsText(manualBitrateKbps)
        }
    }

    func comboBoxSelectionDidChange(_ notification: Notification) { destinationChanged() }

    func isEditingTextField(_ field: NSView) -> Bool {
        guard let responder = window.firstResponder else { return false }
        if responder === field { return true }
        if let textView = responder as? NSTextView, let delegateView = textView.delegate as? NSView {
            return delegateView === field
        }
        return false
    }

    func destinationChanged() {
        guard process == nil else { return }
        if retryEndpoint != nil {
            retry = nil
            rebuildClientHome()
        } else {
            manualConnectButton.isEnabled = process == nil && !awaitingPermission
        }
    }

    func clearRetry() {
        guard retryEndpoint != nil else { return }
        retry = nil
        refreshChrome()
    }

    func note(_ text: String) {
        notes.append(text)
        detail.stringValue = notes.joined(separator: " • ")
    }

    func updateCustomAspectLabel() {
        let w = Int(customWidthField.stringValue.trimmingCharacters(in: .whitespaces)) ?? customWidthVal
        let h = Int(customHeightField.stringValue.trimmingCharacters(in: .whitespaces)) ?? customHeightVal
        if let clamped = ResolutionCatalog.clampCustomResolution(width: w, height: h) {
            let ar = ResolutionCatalog.aspectRatioString(width: clamped.w, height: clamped.h)
            customAspectLabel.stringValue = "→ \(ar)"
            customAspectLabel.textColor = Theme.ok.color
        } else {
            customAspectLabel.stringValue = "640–7680 × 360–4320"
            customAspectLabel.textColor = Theme.warn.color
        }
    }

    func rebuildResolutionPopup(selectingKey: String? = nil) {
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

    func rebuildFpsPopup(selectingFps: Int? = nil) {
        fpsOptions = ResolutionCatalog.fpsOptions(clientNativeHz: clientNativeDisplay?.hz)
        fpsPopup.removeAllItems()
        fpsPopup.addItems(withTitles: fpsOptions.map(\.title))
        if let target = selectingFps {
            if let idx = fpsOptions.firstIndex(where: { $0.value == target }) {
                fpsPopup.selectItem(at: idx)
            } else {
                fpsPopup.selectItem(at: max(0, fpsOptions.count - 1))
                customFpsVal = max(10, min(500, target))
                customFpsField.stringValue = String(customFpsVal)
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

    func formatMbps(_ kbps: Int) -> String {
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
        // Na resolução nativa, só o Host sabe o tamanho da tela.
        let brText = autoBitrateOption.state == .off ? formatMbps(kbps)
            : eff.w == 0 ? "Auto" : "Auto (\(formatMbps(kbps)))"
        let cIdx = max(0, min(Self.codecOptions.count - 1, codecPopup.indexOfSelectedItem))
        let codec = Self.codecOptions[cIdx].key == "auto" ? "Auto" : Self.codecOptions[cIdx].key.uppercased()
        let chroma = yuv444Option.state == .on ? "4:4:4" : "4:2:0"
        let hdr = hdrOption.state == .on ? " · 10 bits" : ""
        let fs = windowModeControl.selectedSegment == 1 ? " · Tela cheia" : ""
        return "\(targetLabel) · \(resText) · \(fps) fps · \(brText) · \(codec) · \(chroma)\(hdr)\(fs)"
    }

    func ensurePopupsPopulated() {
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
        customWidthVal = max(640, min(7680, profiles.object(forKey: "client.customWidth") as? Int ?? 1920)) & ~1
        customHeightVal = max(360, min(4320, profiles.object(forKey: "client.customHeight") as? Int ?? 1080)) & ~1
        customWidthField.stringValue = String(customWidthVal)
        customHeightField.stringValue = String(customHeightVal)

        var rKey = profiles.string(forKey: "client.resolution") ?? "host_native"
        if rKey == "native" { rKey = "host_native" }
        rebuildResolutionPopup(selectingKey: rKey)

        let scaleVal = max(50, min(200, profiles.object(forKey: "client.resolutionScale") as? Int ?? 100))
        scaleSlider.doubleValue = Double((scaleVal / 5) * 5)

        let fpsVal = profiles.object(forKey: "client.fps") as? Int ?? 60
        rebuildFpsPopup(selectingFps: fpsVal)

        let storedBr = profiles.integer(forKey: "client.bitrate")
        if storedBr <= 0 {
            autoBitrateOption.state = .on
            manualBitrateKbps = recommendedBitrateKbps()
        } else {
            autoBitrateOption.state = .off
            manualBitrateKbps = max(500, min(500_000, storedBr))
        }
        bitrateSlider.doubleValue = max(0.5, min(500, Double(manualBitrateKbps) / 1000.0))
        fixedRateOption.state = profiles.bool(forKey: "client.fixedRate") ? .on : .off

        let cKey = profiles.string(forKey: "client.codec") ?? "auto"
        if let idx = Self.codecOptions.firstIndex(where: { $0.key == cKey }) {
            codecPopup.selectItem(at: idx)
        }

        let dtKey: String
        if let savedDt = profiles.string(forKey: "client.displayTarget") {
            dtKey = savedDt
        } else if profiles.bool(forKey: "client.matchDisplay") {
            dtKey = "host_match"
        } else {
            dtKey = "host"
        }
        if let idx = Self.displayTargetOptions.firstIndex(where: { $0.key == dtKey }) {
            displayTargetControl.selectedSegment = idx
        }

        let fsOn = (profiles.string(forKey: "client.windowMode") == "fullscreen") || profiles.bool(forKey: "client.fullscreen")
        windowModeControl.selectedSegment = fsOn ? 1 : 0

        let modeKey = profiles.string(forKey: "client.sessionMode") ?? "desktop"
        sessionModeControl.selectedSegment = modeKey == "game" ? 1 : 0
        yuv444Option.state = (profiles.object(forKey: "client.yuv444") as? Bool ?? false) ? .on : .off
        hdrOption.state = profiles.bool(forKey: "client.hdr") ? .on : .off
        vsyncOption.state = profiles.bool(forKey: "client.vsync") ? .on : .off
        framePacingOption.state = profiles.bool(forKey: "client.framePacing") ? .on : .off
        overlayOption.state = (profiles.object(forKey: "client.overlay") as? Bool ?? profiles.bool(forKey: "streamOverlay")) ? .on : .off
        debugLogsOption.state = StreamLogStore.isDebugEnabled(defaults: defaults) ? .on : .off

        audioOption.state = (profiles.object(forKey: "client.audio") as? Bool ?? true) ? .on : .off
        muteHostOption.state = profiles.bool(forKey: "client.muteHost") ? .on : .off
        onlyVirtualOption.state = profiles.bool(forKey: "client.onlyVirtual") ? .on : .off
        let chKey = profiles.string(forKey: "client.audioChannels") ?? "stereo"
        if let idx = Self.audioChannelOptions.firstIndex(where: { $0.key == chKey }) {
            audioChannelsPopup.selectItem(at: idx)
        }
        micOption.state = profiles.bool(forKey: "client.mic") ? .on : .off

        // The old key held what the session mode picked, not a choice of the person.
        defaults.removeObject(forKey: "client.mouseMode")
        let mKey = profiles.string(forKey: "client.pointerMode") ?? "auto"
        mouseModeControl.selectedSegment = Self.mouseModes.firstIndex(of: mKey) ?? 0
        rawMouseOption.state = profiles.bool(forKey: "client.rawMouse") ? .on : .off

        let scKey = profiles.string(forKey: "client.captureSystemShortcuts") ?? "fullscreen"
        if let idx = Self.shortcutCaptureOptions.firstIndex(where: { $0.key == scKey }) {
            shortcutCaptureControl.selectedSegment = idx
        } else {
            shortcutCaptureControl.selectedSegment = 1
        }

        commandAsControlOption.state = profiles.bool(forKey: "client.commandAsControl") ? .on : .off
        macShortcutsOption.state = (profiles.object(forKey: "client.macShortcuts") as? Bool ?? true) ? .on : .off
        gamepadsOption.state = (profiles.object(forKey: "client.gamepads") as? Bool ?? true) ? .on : .off
        rumbleOption.state = (profiles.object(forKey: "client.rumble") as? Bool ?? true) ? .on : .off
        clipboardOption.state = profiles.bool(forKey: "client.clipboard") ? .on : .off

        let camKey: String
        if let stored = profiles.string(forKey: "client.webcamMode") {
            camKey = stored
        } else if profiles.bool(forKey: "client.cameraObs") {
            camKey = "obs"
        } else if profiles.bool(forKey: "client.cameraPreview") {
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
        profiles.set(selectedResolutionOption().key, forKey: "client.resolution")
        profiles.set(customWidthVal, forKey: "client.customWidth")
        profiles.set(customHeightVal, forKey: "client.customHeight")
        let scalePct = Int((scaleSlider.doubleValue / 5.0).rounded()) * 5
        profiles.set(scalePct, forKey: "client.resolutionScale")
        profiles.set(selectedFps(), forKey: "client.fps")
        let storedBr = autoBitrateOption.state == .on ? 0 : manualBitrateKbps
        profiles.set(storedBr, forKey: "client.bitrate")
        profiles.set(fixedRateOption.state == .on, forKey: "client.fixedRate")
        let cIdx = max(0, min(Self.codecOptions.count - 1, codecPopup.indexOfSelectedItem))
        profiles.set(Self.codecOptions[cIdx].key, forKey: "client.codec")
        let dtKey = selectedDisplayTargetKey()
        profiles.set(dtKey, forKey: "client.displayTarget")
        profiles.set(dtKey == "host_match", forKey: "client.matchDisplay")
        let fsOn = windowModeControl.selectedSegment == 1
        profiles.set(fsOn ? "fullscreen" : "windowed", forKey: "client.windowMode")
        profiles.set(fsOn, forKey: "client.fullscreen")
        profiles.set(sessionModeControl.selectedSegment == 1 ? "game" : "desktop", forKey: "client.sessionMode")
        profiles.set(yuv444Option.state == .on, forKey: "client.yuv444")
        profiles.set(hdrOption.state == .on, forKey: "client.hdr")
        profiles.set(vsyncOption.state == .on, forKey: "client.vsync")
        profiles.set(framePacingOption.state == .on, forKey: "client.framePacing")
        profiles.set(overlayOption.state == .on, forKey: "client.overlay")
        profiles.set(overlayOption.state == .on, forKey: "streamOverlay")
        profiles.set(audioOption.state == .on, forKey: "client.audio")
        profiles.set(muteHostOption.state == .on, forKey: "client.muteHost")
        profiles.set(onlyVirtualOption.state == .on, forKey: "client.onlyVirtual")
        profiles.set(selectedAudioChannelsKey(), forKey: "client.audioChannels")
        profiles.set(micOption.state == .on, forKey: "client.mic")
        profiles.set(selectedMouseMode(), forKey: "client.pointerMode")
        profiles.set(rawMouseOption.state == .on, forKey: "client.rawMouse")
        profiles.set(selectedShortcutCaptureKey(), forKey: "client.captureSystemShortcuts")
        profiles.set(commandAsControlOption.state == .on, forKey: "client.commandAsControl")
        profiles.set(macShortcutsOption.state == .on, forKey: "client.macShortcuts")
        profiles.set(gamepadsOption.state == .on, forKey: "client.gamepads")
        profiles.set(rumbleOption.state == .on, forKey: "client.rumble")
        profiles.set(clipboardOption.state == .on, forKey: "client.clipboard")
        let camKey = selectedWebcamModeKey()
        profiles.set(camKey, forKey: "client.webcamMode")
        profiles.set(camKey == "obs", forKey: "client.cameraObs")
        profiles.set(camKey == "preview", forKey: "client.cameraPreview")
        StreamLogStore.setDebugEnabled(debugLogsOption.state == .on, defaults: defaults)
    }

    func explainMediaFailure(_ type: AVMediaType, denied: Bool) {
        let name = type == .audio ? "Microfone" : "Câmera"
        guard denied else { show(name + " indisponível neste Mac.", error: true); return }
        show(name + " sem permissão. Você pode continuar sem esse recurso.", error: true)
        guard window.attachedSheet == nil else { return }
        let alert = NSAlert()
        alert.messageText = name + " desativado no Stream"
        alert.informativeText = "Ative o Stream nos Ajustes de Privacidade e Segurança. Depois, volte e habilite o recurso na conexão."
        alert.addButton(withTitle: "Abrir Ajustes")
        alert.addButton(withTitle: "Agora não")
        alert.beginSheetModal(for: window) { [weak self] response in
            let pane = type == .audio ? "Microphone" : "Camera"
            guard let self, response == .alertFirstButtonReturn,
                  let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_" + pane),
                  self.openSettingsURL(url) else { return }
            self.permissionGuide.follow(type == .audio ? .mic : .camera)
        }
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
                    self.explainMediaFailure(.audio, denied: !allowed)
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
                    self.explainMediaFailure(.video, denied: !allowed)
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

    static func validClipBasename(_ name: String) -> Bool {
        !name.isEmpty && name.utf8.count <= 255 && name != "." && name != ".."
            && !name.contains("/") && !name.contains("\\")
            && !name.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) })
    }
    static let clipLimit = 3_900_000
    typealias ClipMessage = (kind: Int, data: Data)
    /// The text on its own. A short one goes in the form that every version understands.
    static func textMessage(_ text: Data) -> ClipMessage {
        text.count <= 16384 ? (1, text) : (32, Data([3]) + text)
    }
    static func clipFile(_ url: URL) -> Data? {
        guard validClipBasename(url.lastPathComponent), let data = try? Data(contentsOf: url), data.count <= clipLimit else { return nil }
        let name = Data(url.lastPathComponent.utf8)
        return Data([2, UInt8(name.count >> 8), UInt8(name.count & 0xff)]) + name + data
    }
    /// The image as PNG. It can be over the limit.
    static func clipImage(_ board: NSPasteboard) -> Data? {
        let png = board.data(forType: .png)
        if let png, png.starts(with: HostPanel.pngSig), png.count <= clipLimit { return png }
        guard let tiff = board.data(forType: .tiff), let rep = NSBitmapImageRep(data: tiff) else { return png }
        return rep.representation(using: .png, properties: [:]) ?? png
    }
    /// What goes to the other computer after a copy, in order. Kind 32 with a 5 is a warning: 1 is
    /// too big and 2 is more than one file.
    static func clipMessages(_ board: NSPasteboard) -> [ClipMessage] {
        let tooBig: ClipMessage = (32, Data([5, 1]))
        var text = board.string(forType: .string).map { Data($0.utf8.filter { $0 != 0 }) }
        if text?.isEmpty == true { text = nil }
        let longText = (text?.count ?? 0) > clipLimit
        if longText { text = nil }
        if let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], let url = urls.first {
            let values = urls.count == 1 ? try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]) : nil
            let file = values?.isRegularFile == true ? values?.fileSize : nil
            if let file, file <= clipLimit, let data = clipFile(url) { return [(32, data)] }
            let reason: ClipMessage = (file ?? 0) > clipLimit ? tooBig : (32, Data([5, 2]))
            // Never the image: it may be just the icon of the file.
            return [reason] + (text.map { [textMessage($0)] } ?? [])
        }
        let image = clipImage(board)
        let png = image.flatMap { $0.count <= clipLimit && $0.starts(with: HostPanel.pngSig) ? $0 : nil }
        if let text {
            guard let png, 5 + text.count + png.count <= 4 * 1024 * 1024 else { return [textMessage(text)] }
            let size = withUnsafeBytes(of: UInt32(text.count).bigEndian) { Data($0) }
            return [(32, Data([4]) + size + text + png)]
        }
        let left = longText || (image?.count ?? 0) > clipLimit
        return (left ? [tooBig] : []) + (png.map { [(32, Data([1]) + $0)] } ?? [])
    }
    func pollText() {
        guard syncText, let link = preview, previous != NSPasteboard.general.changeCount else { return }
        let board = NSPasteboard.general
        previous = board.changeCount
        let messages = Self.clipMessages(board)
        link.queue.async { for message in messages { link.send(message.kind, message.data) } }
    }

    func devices(_ event: String) -> Bool {
        let parts = event.split(separator: " ")
        if event == "sound-received" { note("Áudio recebido"); return true }
        if event == "mic-on" { note("Microfone autorizado"); return true }
        if event == "mic-denied" { note("Microfone recusado"); return true }
        if event == "mic-unavailable" { note("Microfone indisponível neste Mac, a voz não está sendo enviada"); return true }
        if event == "mic-back" { note("Microfone de volta"); return true }
        if event == "audio-unavailable" { note("Saída de som indisponível, o vídeo continua"); return true }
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
           let raw = Data(base64Encoded: String(parts[2])) {
            let board = NSPasteboard.general
            if let message = HostPanel.applyRichClipboard(raw, to: board) {
                previous = board.changeCount
                if raw.first == 2 { note(message) }
            }
            return true
        }
        if parts.count == 2, parts[0] == "notice" {
            if let text = HostPanel.notices[String(parts[1])], notes.last != text { note(text) }
            return true
        }
        return false
    }

    @objc func jumpToHostPin() {
        showSection(.host)
        hostPanel.focusPinField()
    }

    @objc func optionChanged() {
        updateAutoBitrate()
        savePersistedClientSettings()
        refreshChrome()
    }

    func updateAutoBitrate() {
        guard autoBitrateOption.state == .on else { return }
        manualBitrateKbps = recommendedBitrateKbps()
        bitrateSlider.doubleValue = max(0.5, min(500, Double(manualBitrateKbps) / 1000.0))
    }

    // Controle deslizante e campo numérico escrevem no mesmo valor.
    func applyScale(_ value: Int) {
        scaleSlider.doubleValue = Double(max(50, min(200, value)))
        scaleSliderChanged()
    }

    func applyFps(_ value: Int) {
        let fps = max(10, min(500, value))
        if let index = fpsOptions.firstIndex(where: { $0.value == fps }) {
            fpsPopup.selectItem(at: index)
        } else {
            customFpsVal = fps
            fpsPopup.selectItem(at: max(0, fpsOptions.count - 1))
        }
        updateAutoBitrate()
        savePersistedClientSettings()
        refreshChrome()
    }

    func applyBitrate(mbps: Double) {
        autoBitrateOption.state = .off
        manualBitrateKbps = max(500, min(500_000, Int((mbps * 1000.0).rounded())))
        bitrateSlider.doubleValue = Double(manualBitrateKbps) / 1000.0
        savePersistedClientSettings()
        refreshChrome()
    }

    @objc func fpsSliderChanged() { applyFps(Int(fpsSlider.doubleValue.rounded())) }
    @objc func resetScale() { applyScale(100) }
    @objc func resetFps() { applyFps(60) }

    @objc func scaleSliderChanged() {
        let snapped = (scaleSlider.doubleValue / 5.0).rounded() * 5.0
        scaleSlider.doubleValue = snapped
        if autoBitrateOption.state == .on {
            manualBitrateKbps = recommendedBitrateKbps()
            bitrateSlider.doubleValue = max(0.5, min(500, Double(manualBitrateKbps) / 1000.0))
        }
        savePersistedClientSettings()
        refreshChrome()
    }

    @objc func bitrateSliderChanged() {
        autoBitrateOption.state = .off
        let rawMbps = (bitrateSlider.doubleValue * 2.0).rounded() / 2.0
        manualBitrateKbps = max(500, min(500_000, Int((rawMbps * 1000.0).rounded())))
        bitrateSlider.doubleValue = Double(manualBitrateKbps) / 1000.0
        savePersistedClientSettings()
        refreshChrome()
    }

    @objc func resetBitrateToDefault() {
        autoBitrateOption.state = .on
        manualBitrateKbps = recommendedBitrateKbps()
        bitrateSlider.doubleValue = max(0.5, min(500, Double(manualBitrateKbps) / 1000.0))
        savePersistedClientSettings()
        refreshChrome()
    }

    func selectedMouseMode() -> String {
        Self.mouseModes[max(0, min(Self.mouseModes.count - 1, mouseModeControl.selectedSegment))]
    }

    // MARK: - Perfis rápidos

    func chooseProfile(_ id: String) {
        guard profiles.exists(id), id != profiles.activeID else { return }
        finishSettingsField()
        profiles.choose(id)
        profileChanged("Perfil \(profiles.activeTitle) em uso.")
    }

    // Um número ainda em edição pertence ao perfil de antes.
    private func finishSettingsField() {
        let fields = [customWidthField, customHeightField, customFpsField, scaleNumberField, bitrateNumberField]
        if fields.contains(where: isEditingTextField) { window.makeFirstResponder(nil) }
    }

    func profileChanged(_ message: String) {
        loadPersistedClientSettings()
        updateAutoBitrate()
        refreshAll()
        guard uiBuilt, window.isVisible else { return }
        Toast.show(process == nil ? message : message + " Vale na próxima conexão.", in: window)
    }

    private func askProfileName(_ title: String, _ text: String, current: String, button: String) -> String? {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = text
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 260, height: 24))
        field.stringValue = current
        field.placeholderString = "Ex.: Notebook, Edição de vídeo"
        alert.accessoryView = field
        alert.addButton(withTitle: button)
        alert.addButton(withTitle: "Cancelar")
        alert.window.initialFirstResponder = field
        return alert.runModal() == .alertFirstButtonReturn ? field.stringValue : nil
    }

    @objc func createProfile() {
        guard profiles.custom.count < ProfileStore.maxProfiles else { return }
        finishSettingsField()
        guard let name = askProfileName("Criar perfil", "Começa com os ajustes de \(profiles.activeTitle). O que você mudar depois fica salvo nele.",
                                        current: "", button: "Criar") else { return }
        profiles.create(name)
        profileChanged("Perfil \(profiles.activeTitle) criado.")
    }

    func renameProfile(_ id: String) {
        guard let name = askProfileName("Renomear perfil", "O nome aparece só neste Mac.", current: profiles.title(id), button: "Salvar"),
              !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        profiles.rename(id, name)
        refreshAll()
    }

    func deleteProfile(_ id: String) {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "Excluir o perfil \(profiles.title(id))?"
        alert.informativeText = id == profiles.activeID ? "Os ajustes dele serão perdidos e o perfil Automático entra no lugar." : "Os ajustes dele serão perdidos."
        alert.addButton(withTitle: "Excluir")
        alert.addButton(withTitle: "Cancelar")
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        removeProfile(id)
    }

    func removeProfile(_ id: String) {
        let active = id == profiles.activeID
        profiles.remove(id)
        if active { profileChanged("Perfil \(profiles.activeTitle) em uso.") } else { refreshAll() }
    }

    @objc func profilePicked() {
        let index = profilePopup.indexOfSelectedItem
        let ids = ReadyProfile.all.map(\.id) + profiles.custom.map(\.id)
        if ids.indices.contains(index) { chooseProfile(ids[index]) }
    }

    @objc func toggleUseHostPassword() {
        hostPasswordField.isHidden = useHostPassword.state != .on
        if useHostPassword.state == .on {
            window.makeFirstResponder(hostPasswordField)
        } else {
            hostPasswordField.stringValue = ""
        }
        rebuildClientHome()
    }

    @objc func openClientAccessibility() {
        hostPanel.openAccessibilitySettings()
    }

    @objc func openBenchmark() {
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

    @objc func scanNow() {
        scan(fresh: true)
    }

    func syncComboBox() {
        guard !isEditingTextField(ip) else { return }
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

    @objc func connectManual() {
        connect()
    }

    @objc func connectSavedDevice(_ sender: NSButton) {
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

    @objc func pairDiscoveredHost(_ sender: NSButton) {
        guard process == nil, !awaitingPermission else { return }
        let unseen = unseenDiscoveredHosts()
        guard sender.tag >= 0, sender.tag < unseen.count else { return }
        ip.stringValue = unseen[sender.tag]
        useHostPassword.state = .off
        hostPasswordField.isHidden = true
        connect()
    }

    @objc func connectDiscoveredHostWithPassword(_ sender: NSButton) {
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
        guard let destination = StreamAddress(host) else {
            show("Use um IPv4 ou IPv6 válido sem a porta (ex.: 192.168.1.10, 100.x.y.z ou IP público).", error: true)
            return
        }
        guard let pw = Self.sanitizedHostPassword(password) else {
            show("Digite a senha permanente do host (4 a 128 caracteres).", error: true)
            return
        }
        ip.stringValue = host
        _ = startConnection(host: host, destination: destination, password: pw)
    }

    func learnPeerCard() {
        guard let mac = peerCard, let endpoint = StreamAddress(ip.stringValue)?.endpoint else { return }
        savedDevices.learnCard(endpoint: endpoint, mac: mac)
    }

    @objc func wakeSavedDevice(_ sender: NSButton) {
        guard sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
        let dev = savedDevices.devices[sender.tag]
        guard let mac = dev.mac, let address = StreamAddress(dev.address) else { return }
        let p = Process()
        p.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
        p.arguments = ["wake", mac, address.host]
        p.terminationHandler = { ended in
            DispatchQueue.main.async {
                self.show(ended.terminationStatus == 0
                    ? "Sinal enviado. \(dev.title) leva alguns segundos para acordar."
                    : "Não foi possível enviar o sinal para acordar \(dev.title).", error: ended.terminationStatus != 0)
            }
        }
        if (try? p.run()) == nil { show("Não foi possível enviar o sinal para acordar \(dev.title).", error: true) }
    }

    @objc func toggleSavedFavorite(_ sender: NSButton) {
        guard sender.tag >= 0, sender.tag < savedDevices.devices.count else { return }
        savedDevices.toggleFavorite(endpoint: savedDevices.devices[sender.tag].endpoint)
        syncComboBox()
        rebuildClientHome()
    }

    @objc func renameSavedDevice(_ sender: NSButton) {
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

    @objc func forgetSavedDevice(_ sender: NSButton) {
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

    @objc func sessionBannerAction() {
        if process != nil {
            connect()
        } else if let retryInfo = retry {
            ip.stringValue = retryInfo.endpoint.replacingOccurrences(of: ":4343", with: "")
            connect()
        } else {
            dismissFeedback()
        }
    }

    @objc func dismissFeedback() {
        activeFeedback = nil
        activeWarning = nil
        lastStatusMessage = ""
        lastStatusIsError = false
        openDetails.subtract(["feedback", "status"])
        refreshChrome()
    }

    @objc func copyLastError() {
        let payload: String
        if let fb = activeFeedback {
            payload = Self.formattedErrorText(fb)
        } else if !lastErrorSummary.isEmpty {
            payload = lastErrorSummary
        } else if !lastErrorLine.isEmpty {
            payload = lastErrorLine
        } else {
            return
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(payload, forType: .string)
        if uiBuilt && window.isVisible { Toast.show("Erro copiado.", in: window) }
    }

    @objc func openLocalNetworkSettings() {
        if openSettingsURL(HostPanel.localNetworkSettingsURL) { permissionGuide.follow(.network) }
    }

    @objc func fallbackToH264() {
        ensurePopupsPopulated()
        // H.264 não cabe em um perfil pronto com o codec travado.
        if profiles.isFixed("client.codec") {
            let name = "Compatível (H.264)"
            if let known = profiles.custom.first(where: { $0.name == name }) {
                profiles.choose(known.id)
                loadPersistedClientSettings()
            } else {
                profiles.create(name)
            }
        }
        if let idx = Self.codecOptions.firstIndex(where: { $0.key == "h264" }) {
            codecPopup.selectItem(at: idx)
        }
        yuv444Option.state = .off
        hdrOption.state = .off
        updateAutoBitrate()
        savePersistedClientSettings()
        activeFeedback = nil
        lastStatusIsError = false
        if process == nil {
            if let retryInfo = retry {
                ip.stringValue = retryInfo.endpoint.replacingOccurrences(of: ":4343", with: "")
            }
            if !ip.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                connect()
                return
            }
        }
        refreshChrome()
    }

    @objc func triggerFeedbackPrimary() {
        guard let action = activeFeedback?.primaryAction else { return }
        performFeedbackAction(action)
    }

    @objc func triggerFeedbackSecondary() {
        guard let action = activeFeedback?.secondaryAction else { return }
        performFeedbackAction(action)
    }

    @objc func dismissWarningBanner() {
        activeWarning = nil
        refreshChrome()
    }

    func performFeedbackAction(_ action: ClientFeedback.Action) {
        switch action {
        case .retry, .pairAgain:
            if let retryInfo = retry {
                ip.stringValue = retryInfo.endpoint.replacingOccurrences(of: ":4343", with: "")
            }
            activeFeedback = nil
            if process == nil, !ip.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                connect()
            } else {
                refreshChrome()
            }
        case .openLocalNetworkSettings:
            openLocalNetworkSettings()
        case .fallbackH264:
            fallbackToH264()
        case .openLogs:
            diagnostics.openLogsFolder()
        }
    }

    static func actionTitle(_ action: ClientFeedback.Action) -> String {
        switch action {
        case .retry: return "Tentar novamente"
        case .pairAgain: return "Parear novamente"
        case .openLocalNetworkSettings: return "Abrir Ajustes de Rede Local"
        case .fallbackH264: return "Tentar em H.264 (4:2:0)"
        case .openLogs: return "Ver Logs"
        }
    }

    static func formattedErrorText(_ fb: ClientFeedback) -> String {
        var lines = [fb.title, fb.guidance]
        if !fb.technicalDetail.isEmpty {
            lines.append("Detalhe técnico: \(fb.technicalDetail)")
        }
        return lines.joined(separator: "\n")
    }

    static func connectionStageInfo(for stage: String) -> (step: Int, label: String) {
        switch stage {
        case "looking", "vault", "":
            return (1, "1/5 · Procurando computador na rede…")
        case "connecting":
            return (2, "2/5 · Conectando ao host (UDP 4343)…")
        case "auth", "authenticated", "code", "trusted":
            return (3, "3/5 · Autenticando dispositivo…")
        case "negotiating", "saving", "paired":
            return (4, "4/5 · Negociando vídeo e captura…")
        case "waiting-video":
            return (5, "5/5 · Aguardando primeiro quadro de vídeo…")
        case "video-ready", "connected":
            return (5, "Conectado")
        default:
            return (2, "Conectando…")
        }
    }

    func startConnectionTimer() {
        connectionTickTimer?.invalidate()
        connectionStartedAt = Date()
        elapsedText = "0s"
        let timer = Timer(timeInterval: 1.0, repeats: true) { [weak self] _ in
            guard let self, self.process != nil, let started = self.connectionStartedAt else { return }
            let secs = max(0, Int(Date().timeIntervalSince(started)))
            self.elapsedText = "\(secs)s"
            self.elapsedLabels.allObjects.forEach { $0.stringValue = self.elapsedText }
        }
        connectionTickTimer = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    func stopConnectionTimer() {
        connectionTickTimer?.invalidate()
        connectionTickTimer = nil
        connectionStartedAt = nil
    }

    /// Asks once on connecting and every 30 s whether the session goes through a relay.
    func watchRelay() {
        guard process != nil, relayTimer == nil, let address = sessionAddress, address.isTailscale else { return }
        let timer = Timer(timeInterval: 30, repeats: true) { [weak self] timer in self?.checkRelay(address.host, timer) }
        relayTimer = timer
        RunLoop.main.add(timer, forMode: .common)
        checkRelay(address.host, timer)
    }

    private func checkRelay(_ host: String, _ watch: Timer) {
        let p = Process(), output = Pipe()
        p.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
        p.arguments = ["relay-check", host]
        p.standardOutput = output
        guard (try? p.run()) != nil else { return }
        DispatchQueue.global().async {
            let data = output.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            let answer = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            DispatchQueue.main.async {
                // An answer for a session that is over is dropped.
                guard self.relayTimer === watch, self.relayed != (answer == "relayed") else { return }
                self.relayed = answer == "relayed"
                self.refreshChrome()
            }
        }
    }

    func stopRelayWatch() {
        relayTimer?.invalidate()
        relayTimer = nil
        relayed = false
    }

    func unseenDiscoveredHosts() -> [String] {
        let savedEndpoints = Set(savedDevices.devices.map(\.endpoint))
        return discoveredHosts.filter { host in
            guard let ep = StreamAddress(host)?.endpoint else { return false }
            return !savedEndpoints.contains(ep)
        }
    }

    func mountHomeUIForTesting() {
        guard let root = window.contentView else { return }
        clientScroll.frame = NSRect(origin: .zero, size: Layout.body)
        clientScroll.documentView = clientDoc
        if clientScroll.superview == nil {
            root.addSubview(clientScroll)
        }
        ip.delegate = self
        hostPasswordField.delegate = self
        uiBuilt = true
        ensureHomeContainersMounted()
        rebuildClientHome()
    }

    func wireControls() {
        ip.delegate = self
        ip.target = self
        ip.action = #selector(connectManual)
        hostPasswordField.delegate = self
        customWidthField.delegate = self
        customHeightField.delegate = self
        customFpsField.delegate = self
        scaleNumberField.delegate = self
        bitrateNumberField.delegate = self
        comparison.isHidden = true

        let actions: [(NSControl, Selector)] = [
            (useHostPassword, #selector(toggleUseHostPassword)),
            (hostPasswordField, #selector(connectManual)),
            (manualConnectButton, #selector(connectManual)),
            (scanButton, #selector(scanNow)),
            (adjustVideoButton, #selector(openClientSettings)),
            (newProfileButton, #selector(createProfile)),
            (profilePopup, #selector(profilePicked)),
            (resolutionPopup, #selector(optionChanged)),
            (scaleSlider, #selector(scaleSliderChanged)),
            (scaleResetButton, #selector(resetScale)),
            (fpsSlider, #selector(fpsSliderChanged)),
            (fpsResetButton, #selector(resetFps)),
            (autoBitrateOption, #selector(optionChanged)),
            (bitrateSlider, #selector(bitrateSliderChanged)),
            (fixedRateOption, #selector(optionChanged)),
            (bitrateResetButton, #selector(resetBitrateToDefault)),
            (codecPopup, #selector(optionChanged)),
            (yuv444Option, #selector(optionChanged)),
            (hdrOption, #selector(optionChanged)),
            (vsyncOption, #selector(optionChanged)),
            (framePacingOption, #selector(optionChanged)),
            (overlayOption, #selector(optionChanged)),
            (audioOption, #selector(optionChanged)),
            (muteHostOption, #selector(optionChanged)),
            (onlyVirtualOption, #selector(optionChanged)),
            (audioChannelsPopup, #selector(optionChanged)),
            (micOption, #selector(authorizeMic(_:))),
            (shortcutAccessButton, #selector(openClientAccessibility)),
            (rawMouseOption, #selector(optionChanged)),
            (commandAsControlOption, #selector(optionChanged)),
            (macShortcutsOption, #selector(optionChanged)),
            (gamepadsOption, #selector(optionChanged)),
            (rumbleOption, #selector(optionChanged)),
            (clipboardOption, #selector(optionChanged)),
            (webcamPopup, #selector(webcamModeChanged)),
            (benchmarkButton, #selector(openBenchmark)),
            (debugLogsOption, #selector(optionChanged)),
            (copyLastErrorButton, #selector(copyLastError))
        ]
        for (control, action) in actions {
            control.target = self
            control.action = action
        }
        for segmented in [displayTargetControl, windowModeControl, sessionModeControl, mouseModeControl, shortcutCaptureControl] {
            segmented.target = self
            segmented.action = #selector(optionChanged)
        }
        for slider in [scaleSlider, fpsSlider, bitrateSlider] {
            slider.trackFillColor = Theme.accent.color
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let atLogin = Self.isLoginLaunch(NSAppleEventManager.shared().currentAppleEvent)
        window.title = "Stream"
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.contentView = shell
        window.setContentSize(Layout.window)
        window.minSize = Layout.minimum

        localAddresses = detectLocalAddresses()
        applyStoredTheme()
        wireControls()
        buildShell()

        hostPanel.onStatusChanged = { [weak self] in self?.refreshChrome() }
        hostPanel.onOpenRequested = { [weak self] in self?.showSection(.host) }
        hostPanel.onPinRequest = { [weak self] in
            guard let self else { return }
            NSApp.requestUserAttention(.informationalRequest)
            if self.comparison.isHidden {
                self.showSection(.host)
                self.hostPanel.focusPinField()
            } else {
                self.refreshChrome()
            }
        }

        loadPersistedClientSettings()
        ip.stringValue = defaults.string(forKey: "ip") ?? savedDevices.devices.first?.address ?? ""
        uiBuilt = true
        syncComboBox()
        showSection(.client)

        Timer.scheduledTimer(withTimeInterval: 0.35, repeats: true) { [weak self] _ in self?.pollText() }
        Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] _ in
            if let self, self.section == .logs { self.logsPage?.reload() }
        }

        hostPanel.prepare()
        hostPanel.startListeningIfIdle()

        scan()
        Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in self?.scanTick() }
        window.center()
        installStatusItem()
        if !atLogin {
            showMainWindow()
            if hostPanel.hasMissingPermissions { openPermissionSettings() }
        }
    }

    static func isLoginLaunch(_ event: NSAppleEventDescriptor?) -> Bool {
        guard let event, event.eventID == kAEOpenApplication else { return false }
        return event.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
    }

    func installStatusItem() {
        guard statusItem == nil else { return }
        // Reuse this window and the existing host when reopened from the menu bar or Dock.
        window.isReleasedWhenClosed = false
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.image = AppIcon.menuBar
        item.button?.toolTip = "Stream"
        item.button?.setAccessibilityLabel("Stream")
        let menu = NSMenu(title: "Stream")
        menu.delegate = self
        menu.addItem(withTitle: "Abrir Stream", action: #selector(showMainWindow), keyEquivalent: "").target = self
        menu.addItem(withTitle: "Configurações…", action: #selector(showSettings), keyEquivalent: "").target = self
        loginItem.target = self
        loginItem.action = #selector(toggleLogin)
        menu.addItem(withTitle: "Permissões deste Mac…", action: #selector(showPermissionGuide), keyEquivalent: "").target = self
        menu.addItem(loginItem)
        menuNeedsUpdate(menu)
        menu.addItem(.separator())
        menu.addItem(withTitle: "Sair do Stream", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "").target = NSApp
        item.menu = menu
        statusItem = item
    }

    // The user may have changed login items in System Settings while Stream was running.
    func menuNeedsUpdate(_ menu: NSMenu) {
        updateLoginItem(loginStatus())
    }

    private func updateLoginItem(_ status: SMAppService.Status) {
        let pending = status == .requiresApproval
        loginItem.title = pending ? "Iniciar com o macOS (aprovar nos Ajustes…)" : "Iniciar com o macOS"
        loginItem.state = pending ? .mixed : (status == .enabled ? .on : .off)
    }

    @objc private func toggleLogin() {
        let previous = loginStatus()
        var failure: Error?
        if previous != .requiresApproval {
            do { try setLoginEnabled(previous != .enabled) }
            catch { failure = error }
        }
        let current = loginStatus()
        updateLoginItem(current)
        if current == .requiresApproval { openLoginSettings() }
        else if let failure { reportLoginError(failure) }
    }

    @objc func showMainWindow() {
        if NSApp.isHidden { NSApp.unhide(nil) }
        NSApp.activate(ignoringOtherApps: true)
        if window.isMiniaturized { window.deminiaturize(nil) }
        window.makeKeyAndOrderFront(nil)
        syncPinSheet()
    }

    @objc func showPermissionGuide() {
        showMainWindow()
        openPermissionSettings()
    }

    @objc func showSettings() {
        showMainWindow()
        if palette != nil { closePalette() }
        showSection(.settings)
    }

    /// Nothing is searched during a session. After it, or when the window shows up again, the
    /// next tick searches at once; then every 5 s, or 60 s with the window out of sight.
    static func scanDue(last: Date?, now: Date, visible: Bool) -> Bool {
        guard let last else { return true }
        return now.timeIntervalSince(last) >= (visible ? 5 : 60)
    }

    func scanTick() {
        let visible = window.occlusionState.contains(.visible)
        if process != nil || (visible && !scanWasVisible) { lastScanAt = nil }
        scanWasVisible = visible
        if process == nil && Self.scanDue(last: lastScanAt, now: Date(), visible: visible) { scan() }
    }

    /// `fresh` also asks Tailscale again instead of using what it said a moment ago.
    func scan(fresh: Bool = false) {
        guard process == nil, !scanning else { return }
        scanning = true
        lastScanAt = Date()
        let savedEndpoints = savedDevices.devices.map(\.endpoint)
        let exe = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")

        let group = DispatchGroup()
        var foundLines: [String] = []
        var probedStates: [HostProbeState] = []

        let scanEnv: [String: String]? = StreamLogStore.isDebugEnabled(defaults: defaults)
            ? ProcessInfo.processInfo.environment.merging(["STREAM_DEBUG_LOG": "1"]) { _, new in new }
            : nil

        group.enter()
        let p = Process(), output = Pipe()
        p.executableURL = exe
        p.arguments = fresh ? ["nearby-info", "fresh"] : ["nearby-info"]
        if let scanEnv { p.environment = scanEnv }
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
            if let scanEnv { pp.environment = scanEnv }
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

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showMainWindow()
        return false
    }

    func applicationWillTerminate(_ notification: Notification) {
        if let statusItem {
            NSStatusBar.system.removeStatusItem(statusItem)
            self.statusItem = nil
        }
        hostPanel.stop()
        if let p = process, p.isRunning { p.terminate() }
    }

    func show(_ message: String, error: Bool = false) {
        comparison.isHidden = true
        lastStatusMessage = message
        lastStatusIsError = error
        status.textColor = error ? Theme.err.color : Theme.text.color
        status.stringValue = message
        if error { openDetails.subtract(["feedback", "status"]) }
        refreshChrome()
        announce(message, error: error)
    }

    func announce(_ message: String, error: Bool) {
        guard uiBuilt, window.isVisible || window.isMiniaturized else { return }
        if error {
            NSApp.requestUserAttention(.informationalRequest)
            if section != .client && section != .session {
                Toast.show(message + " · detalhes em Cliente", in: window)
            } else {
                (section == .session ? sessionScroll : clientScroll).documentView?.scroll(.zero)
                NSAccessibility.post(element: window, notification: .announcementRequested,
                                     userInfo: [.announcement: message, .priority: NSAccessibilityPriorityLevel.high.rawValue])
            }
        } else if process == nil {
            Toast.show(message, in: window)
        }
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
        let av1HwSupported = av1HardwareDecodeSupported()
        var acceptList = ["h264"]
        if codecKey != "h264" && hevcSupported {
            acceptList.append("hevc")
            if hdrOption.state == .on { acceptList.append("10bit") }
        }
        if codecKey == "av1" || (codecKey == "auto" && av1HwSupported) {
            acceptList.append("av1")
        }
        let fsOn = windowModeControl.selectedSegment == 1
        var envMap: [String: String] = [
            "PATH": "/opt/homebrew/bin:/usr/bin:/bin",
            "STREAM_NATIVE": "1",
            "STREAM_ACCEPT": acceptList.joined(separator: ","),
            "STREAM_PAD": "0",
            "STREAM_VIRTUAL_PAD": gamepadsOption.state == .on ? "1" : "0",
            "STREAM_RUMBLE": rumbleOption.state == .on ? "1" : "0",
            "STREAM_MOUSE": selectedMouseMode(),
            "STREAM_MOUSE_RAW": rawMouseOption.state == .on ? "1" : "0",
            "STREAM_CAPTURE_SYS_KEYS": selectedShortcutCaptureKey(),
            "STREAM_CMD_AS_CTRL": commandAsControlOption.state == .on ? "1" : "0",
            "STREAM_MAC_SHORTCUTS": macShortcutsOption.state == .on ? "1" : "0",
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
            "STREAM_PROFILE": profiles.activeTitle,
            "STREAM_CLIENT_PROFILE": "1",
            "STREAM_CLIENT_WIDTH": String(eff.w),
            "STREAM_CLIENT_HEIGHT": String(eff.h),
            "STREAM_CLIENT_FPS": String(fps),
            "STREAM_CLIENT_KBPS": String(brKbps),
            "STREAM_CLIENT_CODEC": codecKey,
            "STREAM_CLIENT_HDR": hdrOption.state == .on ? "1" : "0",
            "STREAM_CLIENT_ADAPT": brKbps > 0 && fixedRateOption.state == .on ? "0" : "1",
            "STREAM_CLIENT_MATCH_DISPLAY": dtKey == "host_match" ? "1" : "0",
            "STREAM_CLIENT_VIRTUAL_DISPLAY": dtKey == "virtual" ? "1" : "0",
            "STREAM_CLIENT_ONLY_VIRTUAL": onlyVirtualOption.state == .on ? "1" : "0",
            "STREAM_CLIENT_MUTE_HOST": muteHostOption.state == .on ? "1" : "0",
            "STREAM_CLIENT_YUV444": yuv444Option.state == .on ? "1" : "0",
            "STREAM_CLIENT_GAME_MODE": sessionModeControl.selectedSegment == 1 ? "1" : "0"
        ]
        if StreamLogStore.isDebugEnabled(defaults: defaults) {
            envMap["STREAM_DEBUG_LOG"] = "1"
        }
        return envMap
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
        guard let destination = StreamAddress(host) else {
            show("Use um IPv4 ou IPv6 válido sem a porta (ex.: 192.168.1.10, 100.x.y.z ou IP público).", error: true)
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

    func startConnection(host: String, destination: StreamAddress, password: String?) -> Bool {
        let p = Process(), input = Pipe(), output = Pipe(), errPipe = Pipe()
        p.executableURL = Bundle.main.executableURL!.deletingLastPathComponent().appendingPathComponent("stream")
        p.arguments = launchArguments(endpoint: destination.endpoint, record: destination.record, usePassword: password != nil)
        // A saved preference is not authorization. Mask only the current session.
        var session = sessionEnvironment()
        let micBlocked = micOption.state == .on && !PermissionGuide.Access.mic.granted
        let cameraBlocked = selectedWebcamModeKey() != "off" && !PermissionGuide.Access.camera.granted
        if micBlocked { session["STREAM_MIC"] = "0" }
        if cameraBlocked {
            session["STREAM_PREVIEW"] = "0"
            session["STREAM_CAMERA_APPS"] = "0"
        }
        session["STREAM_LOCAL_ACCESS"] = [
            hostPanel.permissionProvider().capture, accessibilityGranted(),
            PermissionGuide.Access.mic.granted, PermissionGuide.Access.camera.granted
        ].map { $0 ? "1" : "0" }.joined()
        p.environment = ProcessInfo.processInfo.environment.merging(session) { _, new in new }
        p.standardInput = input
        p.standardOutput = output
        p.standardError = errPipe
        do { try p.run() } catch {
            show("Falha ao iniciar o cliente. " + error.localizedDescription, error: true)
            return false
        }
        savePersistedClientSettings()
        openedFullscreen = windowModeControl.selectedSegment == 1
        sessionProfile = profiles.activeID
        defaults.set(openedFullscreen, forKey: "player.fullscreen")
        clearRetry()
        activeFeedback = nil
        activeWarning = nil
        peerCertificate = nil
        peerCard = nil
        process = p
        activeEndpoint = destination.endpoint
        sessionAddress = destination
        stopRelayWatch()
        notes.removeAll()
        detail.stringValue = ""
        lastErrorLine = ""
        if micBlocked { note("Microfone sem permissão neste Mac. A sessão continua sem voz.") }
        if cameraBlocked { note("Câmera sem permissão neste Mac. A sessão continua sem webcam.") }
        nearbyEndpoint = destination.endpoint
        pipe = input.fileHandleForWriting
        stage = "looking"
        unsaved = false
        StreamLogStore.append(source: "client", line: "starting connection to \(destination.endpoint)")
        StreamLogStore.append(source: "client", line: "profile=\(profiles.ready?.id ?? "custom") yuv444=\(yuv444Option.state == .on ? 1 : 0) "
            + "mouse=\(selectedMouseMode()) game=\(sessionModeControl.selectedSegment == 1 ? 1 : 0)")
        startConnectionTimer()
        show("1/5 · Procurando computador na rede…")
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
                    if !line.isEmpty {
                        StreamLogStore.append(source: "client-stderr", line: line)
                        if !line.contains("Stats {") {
                            let clipped = String(line.prefix(200))
                            DispatchQueue.main.async {
                                if clipped.hasPrefix("Error:") || self.lastErrorLine.isEmpty || !self.lastErrorLine.hasPrefix("Error:") {
                                    self.lastErrorLine = clipped
                                }
                            }
                        }
                    }
                }
            }
            let tail = String(decoding: errBuffer, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            if !tail.isEmpty {
                StreamLogStore.append(source: "client-stderr", line: tail)
                if !tail.contains("Stats {") {
                    let clipped = String(tail.prefix(200))
                    DispatchQueue.main.async {
                        if clipped.hasPrefix("Error:") || self.lastErrorLine.isEmpty || !self.lastErrorLine.hasPrefix("Error:") {
                            self.lastErrorLine = clipped
                        }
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

    static func feedbackForErrorCode(_ code: String, humanMessage: String, hostIP: String) -> ClientFeedback {
        let cleanMsg = humanMessage.trimmingCharacters(in: .whitespacesAndNewlines)
        switch code {
        case "host-missing-screen-recording":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Permissão de Gravação de Tela pendente no Mac Host",
                guidance: "No Mac Host, abra Ajustes do Sistema → Privacidade e Segurança → Gravação de Tela, ative o Stream e clique em Reabrir Stream.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "host-missing-accessibility":
            return ClientFeedback(
                kind: .warning,
                code: code,
                title: "Conectado em modo somente visualização (Host sem Acessibilidade)",
                guidance: "No Mac Host, abra Ajustes do Sistema → Privacidade e Segurança → Acessibilidade e ative o Stream para permitir mouse e teclado.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "host-capture-failed":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Falha ao capturar a tela no Host",
                guidance: "O Host não conseguiu iniciar a captura de vídeo. Confira a permissão de Gravação de Tela e se há um monitor ativo no outro computador.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "host-busy":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "O Host já está em outra sessão",
                guidance: "Encerre a sessão ativa no outro aparelho ou pause o Host antes de conectar novamente.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "host-closed":
            return ClientFeedback(
                kind: .warning,
                code: code,
                title: "O compartilhamento foi encerrado no outro computador",
                guidance: "Para voltar, ative o compartilhamento no Host e conecte de novo.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "session-replaced":
            return ClientFeedback(
                kind: .warning,
                code: code,
                title: "Sessão aberta em outra janela",
                guidance: "Este aparelho abriu uma sessão nova com o mesmo Host, e esta foi encerrada.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "host-peer-limit":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Limite de dispositivos pareados atingido no Host",
                guidance: "No Host, remova um aparelho antigo em Este Mac → Dispositivos pareados e tente conectar novamente.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "host-display-unavailable":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Nenhum monitor disponível no Host",
                guidance: "O Host não encontrou um monitor ativo para transmitir. Conecte um monitor ou selecione Monitor Virtual nas Configurações.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "pin-expired":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "PIN de pareamento expirado",
                guidance: "O prazo para confirmar o PIN no Host acabou. Clique em Parear novamente para gerar um novo código.",
                technicalDetail: cleanMsg,
                primaryAction: .pairAgain,
                secondaryAction: .openLogs
            )
        case "local-network-denied":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Permissão de Rede Local bloqueada neste Mac",
                guidance: "O macOS impediu o Stream de acessar a rede local. Abra Ajustes do Sistema → Privacidade e Segurança → Rede Local e ative o Stream.",
                technicalDetail: cleanMsg,
                primaryAction: .openLocalNetworkSettings,
                secondaryAction: .retry
            )
        case "udp-4343-blocked":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Porta UDP 4343 bloqueada pelo firewall",
                guidance: "A descoberta (UDP 4344) respondeu, mas o tráfego de sessão na porta UDP 4343 está bloqueado. Libere UDP 4343 no firewall do Host.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "host-unreachable":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Host inacessível (\(hostIP.isEmpty ? "rede" : hostIP))",
                guidance: "Não foi possível alcançar o computador. Confira se o Stream está aberto no Host, se ambos estão na mesma rede/Tailscale e se o IP está correto.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "video-timeout":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Conectado, mas nenhum quadro de vídeo foi recebido",
                guidance: "O Host autenticou a conexão, mas nenhum quadro chegou. Confira a captura e o codificador nos logs do Host.",
                technicalDetail: cleanMsg,
                primaryAction: .fallbackH264,
                secondaryAction: .openLogs
            )
        case "decoder-failed":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Falha ao decodificar o vídeo neste Mac",
                guidance: "O decodificador de vídeo encontrou erro com o codec ou perfil atual. Use H.264 (4:2:0) para máxima compatibilidade.",
                technicalDetail: cleanMsg,
                primaryAction: .fallbackH264,
                secondaryAction: .openLogs
            )
        case "pin-wrong":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "PIN incorreto",
                guidance: "O código digitado no Host não conferiu. Clique em Parear novamente e confirme os 4 dígitos.",
                technicalDetail: cleanMsg,
                primaryAction: .pairAgain,
                secondaryAction: .openLogs
            )
        case "pin-denied", "refused":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Conexão recusada pelo Host",
                guidance: "O pedido foi recusado no computador remoto. Solicite novamente se quiser parear.",
                technicalDetail: cleanMsg,
                primaryAction: .pairAgain,
                secondaryAction: .openLogs
            )
        case "password-wrong":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Senha permanente incorreta",
                guidance: "A senha informada não confere com a senha cadastrada no Host. Confira a senha ou pareie usando PIN.",
                technicalDetail: cleanMsg,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        case "password-disabled":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Host sem senha permanente configurada",
                guidance: "Este computador não tem senha permanente ativa. Desmarque a opção de senha e conecte usando o PIN de 4 dígitos.",
                technicalDetail: cleanMsg,
                primaryAction: .pairAgain,
                secondaryAction: .openLogs
            )
        case "certificate":
            return ClientFeedback(
                kind: .error,
                code: code,
                title: "Certificado do Host mudou",
                guidance: "O computador remoto gerou uma nova identidade. Clique em Parear novamente para confirmar o novo vínculo.",
                technicalDetail: cleanMsg,
                primaryAction: .pairAgain,
                secondaryAction: .openLogs
            )
        default:
            return ClientFeedback(
                kind: .error,
                code: code,
                title: cleanMsg.isEmpty ? "Falha na conexão (\(code))" : cleanMsg,
                guidance: "Verifique a rede, as permissões no Host e abra a pasta de logs se o problema persistir.",
                technicalDetail: cleanMsg.isEmpty ? code : "",
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        }
    }

    static func feedbackForWarningCode(_ code: String, humanMessage: String) -> ClientFeedback {
        let cleanMsg = humanMessage.trimmingCharacters(in: .whitespacesAndNewlines)
        switch code {
        case "host-missing-accessibility":
            return ClientFeedback(
                kind: .warning,
                code: code,
                title: "Conectado em modo somente visualização (Host sem Acessibilidade)",
                guidance: cleanMsg.isEmpty
                    ? "Para liberar mouse e teclado, ative o Stream em Ajustes do Sistema → Privacidade e Segurança → Acessibilidade no Mac Host."
                    : cleanMsg,
                technicalDetail: "",
                primaryAction: nil,
                secondaryAction: nil
            )
        case "video-stalled":
            return ClientFeedback(
                kind: .warning,
                code: code,
                title: "Vídeo temporariamente interrompido",
                guidance: cleanMsg.isEmpty ? "Aguardando novos quadros do Host…" : cleanMsg,
                technicalDetail: "",
                primaryAction: nil,
                secondaryAction: nil
            )
        case "host-option":
            return ClientFeedback(
                kind: .warning,
                code: code,
                title: "Uma opção ficou de fora",
                guidance: cleanMsg.isEmpty ? "O outro computador não entende uma das opções pedidas." : cleanMsg,
                technicalDetail: "",
                primaryAction: nil,
                secondaryAction: nil
            )
        default:
            return ClientFeedback(
                kind: .warning,
                code: code,
                title: "Aviso (\(code))",
                guidance: cleanMsg.isEmpty ? "O Host informou um aviso durante a sessão." : cleanMsg,
                technicalDetail: "",
                primaryAction: nil,
                secondaryAction: nil
            )
        }
    }

    func update(_ event: String) {
        if stage == "cancelled" { return }
        if event.hasPrefix("error ") {
            StreamLogStore.append(source: "client", line: event)
            let rest = String(event.dropFirst("error ".count))
            let parts = rest.split(separator: " ", maxSplits: 1)
            let code = parts.first.map(String.init) ?? "unknown"
            let human = parts.count > 1 ? String(parts[1]) : ""
            var fb = Self.feedbackForErrorCode(code, humanMessage: human, hostIP: ip.stringValue)
            if fb.technicalDetail.isEmpty && !lastErrorLine.isEmpty {
                fb.technicalDetail = lastErrorLine
            }
            activeFeedback = fb
            lastErrorSummary = Self.formattedErrorText(fb)
            if !human.isEmpty {
                lastErrorLine = human
            }
            stage = code
            show(fb.title, error: fb.kind == .error)
            return
        }
        if event.hasPrefix("warning ") {
            StreamLogStore.append(source: "client", line: event)
            let rest = String(event.dropFirst("warning ".count))
            let parts = rest.split(separator: " ", maxSplits: 1)
            let code = parts.first.map(String.init) ?? "warning"
            let human = parts.count > 1 ? String(parts[1]) : ""
            activeWarning = Self.feedbackForWarningCode(code, humanMessage: human)
            refreshChrome()
            return
        }
        if event.hasPrefix("peer-cert ") {
            let digest = event.dropFirst(10)
            peerCertificate = digest.utf8.count == 64 && digest.allSatisfy({ $0.isHexDigit }) ? String(digest) : nil
            return
        }
        if event.hasPrefix("host-card ") {
            let card = event.dropFirst(10)
            guard card.utf8.count == 17 else { return }
            peerCard = String(card)
            learnPeerCard()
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
            show("4/5 · Pareado! Negociando vídeo e captura…")
        case "revoked": show("Acesso revogado no host. Iniciando novo pareamento…")
        case "pin-wrong", "pin-denied", "password-wrong", "password-disabled", "host-display-unavailable", "refused":
            let fb = Self.feedbackForErrorCode(event, humanMessage: "", hostIP: ip.stringValue)
            activeFeedback = fb
            lastErrorSummary = Self.formattedErrorText(fb)
            show(fb.title, error: true)
        case "negotiating": show("4/5 · Negociando vídeo e captura…")
        case "looking": show("1/5 · Procurando computador na rede…")
        case "retry-refused": show("O pareamento anterior não está disponível.")
        case "trusted": show("3/5 · Dispositivo pareado. Autenticando…")
        case "saving": show("4/5 · Salvando o acesso nas Chaves…")
        case "vault": show("1/5 · Buscando pareamento salvo…")
        case "code": show("3/5 · Verificando credencial…")
        case "connecting": show("2/5 · Conectando ao host (UDP 4343)…")
        case "auth": show("3/5 · Autenticando dispositivo…")
        case "authenticated":
            defaults.set(ip.stringValue, forKey: "ip")
            show("3/5 · Autenticado. Negociando vídeo e captura…")
        case "waiting-video":
            show("5/5 · Aguardando primeiro quadro de vídeo…")
        case "video-ready":
            watchRelay()
            stopConnectionTimer()
            activeFeedback = nil
            show("Conectado a \(ip.stringValue).")
        case "unsaved": unsaved = true; return
        // The session goes on, so the stage stays as it was.
        case "reconnecting": stopRelayWatch(); show("A rede caiu. Reconectando a \(connectionName())…"); return
        case "reconnected": watchRelay(); show("Conectado a \(ip.stringValue)."); return
        case "capture-interrupted": show("A captura do PC foi interrompida. O Windows pode estar bloqueado ou pedindo autorização."); return
        case "capture-resumed": show("Conectado a \(ip.stringValue)."); return
        case "connected":
            watchRelay()
            stopConnectionTimer()
            comparison.isHidden = true
            activeFeedback = nil
            if !unsaved {
                if let saved = savedDevices.remember(address: ip.stringValue, fingerprint: peerCertificate, manualRecord: nil),
                   saved.name.isEmpty,
                   let knownName = discoveredNames[ip.stringValue] ?? deviceStatuses[saved.endpoint]?.name,
                   !knownName.isEmpty {
                    savedDevices.rename(endpoint: saved.endpoint, name: knownName)
                }
                learnPeerCard()
                syncComboBox()
            }
            show("Conectado a \(ip.stringValue).")
        case "certificate": break
        default: return
        }
        stage = event
        refreshChrome()
    }

    // The player keeps this key up to date. The next session opens as this one ended, unless nothing
    // changed there: then the control stays as the person has it now.
    func keepWindowMode() {
        guard let opened = openedFullscreen else { return }
        openedFullscreen = nil
        let last = defaults.bool(forKey: "player.fullscreen")
        guard last != opened, sessionProfile == nil || sessionProfile == profiles.activeID else { return }
        windowModeControl.selectedSegment = last ? 1 : 0
        profiles.set(last ? "fullscreen" : "windowed", forKey: "client.windowMode")
        profiles.set(last, forKey: "client.fullscreen")
    }

    func finish(_ success: Bool) {
        keepWindowMode()
        stopConnectionTimer()
        stopRelayWatch()
        let certificate = peerCertificate
        peerCertificate = nil
        peerCard = nil
        let failedEndpoint = nearbyEndpoint
        nearbyEndpoint = nil
        activeEndpoint = nil
        stopExtras()
        process = nil
        comparison.isHidden = true
        if stage == "cancelled" {
            activeFeedback = nil
            show("Conexão encerrada.")
            return
        }
        if success {
            activeFeedback = nil
            lastStatusMessage = ""
            lastStatusIsError = false
            refreshChrome()
            if uiBuilt && window.isVisible { Toast.show("Sessão encerrada.", in: window) }
            return
        }
        // Preserve any structured error feedback received before process exit!
        if var fb = activeFeedback {
            if fb.technicalDetail.isEmpty && !lastErrorLine.isEmpty {
                fb.technicalDetail = lastErrorLine
                activeFeedback = fb
            }
            if detail.stringValue.isEmpty && !lastErrorLine.isEmpty {
                detail.stringValue = lastErrorLine
            }
            lastErrorSummary = Self.formattedErrorText(fb)
            show(fb.title, error: fb.kind == .error)
            return
        }
        // Never drop lastErrorLine even when failing after "connected" / "video-ready"!
        if (stage == "connected" || stage == "video-ready"), !unsaved, let failedEndpoint, let certificate,
           StreamAddress(ip.stringValue)?.endpoint == failedEndpoint {
            retry = (failedEndpoint, certificate, false)
            let fb = ClientFeedback(
                kind: .error,
                code: "session-interrupted",
                title: "Sessão interrompida em \(ip.stringValue)",
                guidance: lastErrorLine.isEmpty
                    ? "A sessão foi encerrada inesperadamente. Clique em Tentar novamente ou confira os logs."
                    : "A sessão foi encerrada inesperadamente. Veja o detalhe técnico abaixo ou abra os logs.",
                technicalDetail: lastErrorLine,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
            activeFeedback = fb
            lastErrorSummary = Self.formattedErrorText(fb)
            if detail.stringValue.isEmpty && !lastErrorLine.isEmpty {
                detail.stringValue = lastErrorLine
            }
            show(fb.title, error: true)
            return
        }
        let fallbackCode: String
        switch stage {
        case "pin-wrong", "pin-denied", "password-wrong", "password-disabled", "host-display-unavailable", "certificate", "refused":
            fallbackCode = stage
        case "looking":
            fallbackCode = "host-unreachable"
        case "connecting":
            fallbackCode = "host-unreachable"
        case "waiting-video":
            fallbackCode = "video-timeout"
        case "authenticated":
            fallbackCode = "host-capture-failed"
        case "auth", "negotiating":
            fallbackCode = stage
        default:
            fallbackCode = "connection-failed"
        }
        var fb: ClientFeedback
        if fallbackCode == "auth" {
            fb = ClientFeedback(
                kind: .error,
                code: "auth",
                title: "Falha na autenticação com o Host",
                guidance: "Confira as permissões e o vínculo deste aparelho no Host e tente novamente.",
                technicalDetail: lastErrorLine,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        } else if fallbackCode == "negotiating" {
            fb = ClientFeedback(
                kind: .error,
                code: "negotiating",
                title: "A conexão terminou durante a negociação",
                guidance: "A negociação terminou sem confirmação. Confira os logs do Host para identificar a causa.",
                technicalDetail: lastErrorLine,
                primaryAction: .fallbackH264,
                secondaryAction: .openLogs
            )
        } else if fallbackCode == "connection-failed" {
            fb = ClientFeedback(
                kind: .error,
                code: "connection-failed",
                title: "A conexão não pôde ser concluída",
                guidance: "Verifique se o Stream está aberto no Host, se a rede/Tailscale está acessível e confira os logs se persistir.",
                technicalDetail: lastErrorLine,
                primaryAction: .retry,
                secondaryAction: .openLogs
            )
        } else {
            fb = Self.feedbackForErrorCode(fallbackCode, humanMessage: lastErrorLine, hostIP: ip.stringValue)
            if fb.technicalDetail.isEmpty && !lastErrorLine.isEmpty {
                fb.technicalDetail = lastErrorLine
            }
        }
        activeFeedback = fb
        lastErrorSummary = Self.formattedErrorText(fb)
        if detail.stringValue.isEmpty && !lastErrorLine.isEmpty {
            detail.stringValue = lastErrorLine
        }
        show(fb.title, error: true)
    }
}

let client = Client()
#if CLIENT_TEST
ClientTest.run(client)
#else
app.delegate = client
app.run()
#endif
