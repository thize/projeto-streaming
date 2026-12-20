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
    }

    private func discardGrants() {
        grantGeneration = UUID()
        grantEndpoint = nil
        for i in temporaryOptions { options[i].state = .off }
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

    let window = NSWindow(contentRect: NSMakeRect(0, 0, 460, 575),
                          styleMask: [.titled, .closable, .miniaturizable],
                          backing: .buffered, defer: false)
    let hostPanel = HostPanel()
    let diagnostics = Diagnostics()
    @objc func share() { hostPanel.open() }
    let ip = NSComboBox(frame: NSMakeRect(24, 218, 412, 28))
    let heading = NSTextField(labelWithString: "Computadores próximos")
    let hint = NSTextField(labelWithString: "Buscando na rede local…")
    let guest = NSButton(checkboxWithTitle: "Entrar com senha", target:nil, action:nil)
    let manual = NSButton(checkboxWithTitle: "Convite manual", target: nil, action: nil)
    var scanning = false
    let token = NSSecureTextField(frame: NSMakeRect(24, 120, 412, 26))
    let comparison = NSTextField(labelWithString: "")
    let status = NSTextField(wrappingLabelWithString: "")
    let button = NSButton(title: "Conectar", target: nil, action: nil)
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
        }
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


    func applicationDidFinishLaunching(_ notification: Notification) {
        window.title = "Stream"
        let shareButton = NSButton(title: "Compartilhar este Mac", target: self, action: #selector(share))
        shareButton.frame = NSMakeRect(17,14,192,34)
        window.contentView?.addSubview(shareButton)
        window.isReleasedWhenClosed = false
        window.contentView?.addSubview(diagnostics.button)
        heading.frame = NSMakeRect(24, 258, 254, 32)
        heading.font = .systemFont(ofSize: 21, weight: .semibold)
        hint.frame = NSMakeRect(24, 192, 412, 21)
        hint.textColor = .secondaryLabelColor
        hint.font = .systemFont(ofSize: 12)
        manual.frame = NSMakeRect(24, 155, 200, 26)
        guest.frame = NSMakeRect(230,414,206,26)
        guest.target = self; guest.action = #selector(selectGuest)
        window.contentView?.addSubview(guest)
        manual.target = self
        manual.action = #selector(selectManual)
        token.isHidden = true
        ip.delegate = self
        token.delegate = self
        resetAccess.target = self
        resetAccess.action = #selector(clearTemporaryAccess)
        resetAccess.frame = NSMakeRect(286,517,156,32)
        resetAccess.toolTip = "Desativar microfone, câmeras e texto para a próxima conexão"
        window.contentView?.addSubview(resetAccess)
        ip.placeholderString = "Escolha um PC ou digite o IP"
        ip.stringValue = UserDefaults.standard.string(forKey: "ip") ?? ""
        token.placeholderString = "Código ou deixe em branco se já salvou"
        comparison.frame = NSMakeRect(24, 114, 412, 36)
        comparison.font = .monospacedDigitSystemFont(ofSize: 26, weight: .semibold)
        comparison.textColor = .controlAccentColor
        comparison.isHidden = true
        status.frame = NSMakeRect(24, 52, 412, 62)
        button.frame = NSMakeRect(300, 14, 142, 34)
        button.target = self
        button.action = #selector(connect)
        button.keyEquivalent = "\r"
        for view in [heading, hint, ip, manual, token, comparison, status, button] { window.contentView?.addSubview(view) }
        for view in [heading, hint, ip, manual, token, comparison] { view.frame.origin.y += 259 }
        for (i, option) in options.enumerated() {
            option.frame = NSMakeRect(24, 342 - CGFloat(i * 25), 418, 24)
            window.contentView?.addSubview(option)
            if temporaryOptions.contains(i) { option.target = self; option.action = #selector(authorize) }
        }
        options[0].state = .on
        for i in [5,6] { options[i].state = UserDefaults.standard.bool(forKey: "disabled-\(i)") ? .off : .on }
        detail.frame = NSMakeRect(24, 116, 412, 45)
        detail.font = .systemFont(ofSize: 12)
        detail.textColor = .secondaryLabelColor
        window.contentView?.addSubview(detail)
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
            return
        }
        show(token.isHidden ? "Ative o compartilhamento no computador. Na primeira conexão, confira os números e escolha o acesso no PC." : "Use o código do agente ou o pareamento já salvo para este IP.")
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
                if self.ip.objectValues as? [String] != hosts {
                    let current = self.ip.stringValue
                    // Refreshing suggestions is not a user change of destination.
                    self.ip.delegate = nil
                    defer { self.ip.delegate = self }
                    self.ip.removeAllItems()
                    self.ip.addItems(withObjectValues: hosts)
                    self.ip.stringValue = current.isEmpty && hosts.count == 1 ? hosts[0] : current
                }
                if hosts.isEmpty {
                    self.hint.stringValue = "Buscando PCs… Você também pode digitar o IP do computador."
                } else if hosts.contains(self.ip.stringValue) {
                    self.hint.stringValue = "PC disponível na rede local"
                } else {
                    self.hint.stringValue = "Escolha um dos PCs disponíveis na lista."
                }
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
        status.textColor = error ? .systemRed : .labelColor
        status.stringValue = message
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
            "STREAM_SELECTED_SCREEN": selected(4) ? "1" : "0"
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
        clearRetry()
        peerCertificate = nil
        process = p
        resetAccess.isEnabled = false
        notes.removeAll()
        detail.stringValue = ""
        options.forEach { $0.isEnabled = false }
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
            show("Compare os números. Se coincidirem, confirme o registro e o tipo de acesso no computador.")
            comparison.stringValue = String(event.dropFirst(8))
            comparison.isHidden = false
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
            show("Conectado a \(ip.stringValue)." + (unsaved ? " Não foi possível salvar o código. Use-o novamente na próxima conexão." : ""))
        case "certificate": break
        default: return
        }
        stage = event
    }

    func finish(_ success: Bool) {
        let certificate = peerCertificate
        peerCertificate = nil
        let failedEndpoint = nearbyEndpoint
        nearbyEndpoint = nil
        stopExtras()
        options.forEach { $0.isEnabled = true }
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
