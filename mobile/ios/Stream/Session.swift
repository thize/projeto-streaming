import SwiftUI
import Security
import AVFoundation

enum Vault {
    static func query(_ ip: String) -> [String: Any] {
        var service = "local.stream.mobile"
        #if DEBUG && targetEnvironment(simulator)
        let env = ProcessInfo.processInfo.environment
        if env["STREAM_UI_OFFLINE"] == "1", let id = UUID(uuidString:env["STREAM_TEST_PROFILES"] ?? "") {
            service = "local.stream.test." + id.uuidString
        }
        if let test = env["STREAM_TEST_PAIR"] ?? env["STREAM_TEST_CLEAN"], test.hasPrefix("local.stream.test.") { service = test }
        #endif
        return [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
         kSecAttrAccount as String: ip]
    }
    enum Lookup {
        case stored(String)
        case missing
        case unavailable
        case unreadable
    }
    static func lookup(_ ip: String) -> Lookup {
        var q = query(ip)
        q[kSecReturnData as String] = true
        var value: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &value)
        if status == errSecItemNotFound { return .missing }
        guard status == errSecSuccess else { return .unavailable }
        guard let data = value as? Data, let token = Registration.readable(data) else { return .unreadable }
        return .stored(token)
    }
    static func save(_ data: Data, _ ip: String) -> Bool {
        var q = query(ip)
        q[kSecValueData as String] = data
        q[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let result = SecItemAdd(q as CFDictionary, nil)
        #if DEBUG && targetEnvironment(simulator)
        if result != errSecSuccess { NSLog("Stream Keychain status %d", result) }
        #endif
        return result == errSecSuccess
    }
    static func upsert(_ data: Data, _ ip: String) -> Bool {
        if save(data, ip) { return true }
        let status = SecItemUpdate(query(ip) as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        return status == errSecSuccess
    }
    static func allSavedHosts() -> [String] {
        var q = query("")
        q.removeValue(forKey: kSecAttrAccount as String)
        q[kSecReturnAttributes as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitAll
        var value: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &value)
        guard status == errSecSuccess, let rows = value as? [[String: Any]] else { return [] }
        var hosts = [String]()
        for row in rows {
            if let ip = row[kSecAttrAccount as String] as? String, !ip.isEmpty,
               case .stored = lookup(ip) {
                hosts.append(ip)
            }
        }
        return hosts
    }
}

final class Worker {
    let ptr = stream_new()!
    let ip: String
    private let registered: Bool
    // The password may register this device or only open a session to watch. The computer decides.
    private let byPassword: Bool
    var registeredAccess: Bool { byPassword ? registration.stored : registered }
    let invitationToSave: String?
    let registration = Registration()
    let resuming: Bool
    fileprivate func saveRegistration(_ data: Data) -> Bool {
        guard registered || byPassword, !ip.isEmpty, Registration.readable(data) != nil else { return false }
        // A new access by password replaces a credential that the computer may have removed.
        return registration.save { byPassword ? Vault.upsert(data,ip) : Vault.save(data,ip) }
    }
    var retryable = false
    let audio: Bool
    let absolute: Bool
    let voice: Bool
    let preview: Bool
    let library: Bool
    var camera: Camera?
    var active = true
    private let captureLock = NSLock()
    private var _microphoneRevoked = false
    private var _cameraRevoked = false
    var microphoneRevoked: Bool { captureLock.withLock { _microphoneRevoked } }
    var cameraRevoked: Bool { captureLock.withLock { _cameraRevoked } }
    var cameraAllowed: Bool { captureLock.withLock { preview && !_cameraRevoked } }
    // Close the native queue before stopping a producer with callbacks in flight.
    func disableMicrophone() {
        captureLock.withLock {
            _microphoneRevoked = true
            stream_revoke_capture(ptr, 1)
        }
        mic?.stop()
        mic = nil
    }
    func disableCamera() {
        captureLock.withLock {
            _cameraRevoked = true
            stream_revoke_capture(ptr, 2)
        }
        camera?.stop()
        camera = nil
    }
    @discardableResult
    func sendPreview(_ base: UnsafePointer<UInt8>, length: Int32) -> Bool {
        captureLock.withLock {
            guard preview, !_cameraRevoked else { return false }
            return stream_preview(ptr, base, length) == 1
        }
    }
    @discardableResult
    func sendVirtualCamera(_ jpeg: Data) -> Bool {
        guard VirtualCameraFrame.isValidJPEG(jpeg) else { return false }
        return captureLock.withLock {
            guard preview, !_cameraRevoked else { return false }
            return jpeg.withUnsafeBytes { raw in
                guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return false }
                return stream_camera_virtual(ptr, base, Int32(jpeg.count)) == 1
            }
        }
    }
    @discardableResult
    func sendGamepad(_ snapshot: GamepadSnapshot) -> Bool {
        guard snapshot.slot < UInt8(GamepadSlots<AnyObject>.maxSlots) else { return false }
        return stream_gamepad(
            ptr, snapshot.slot, snapshot.attached ? 1 : 0, snapshot.buttons, snapshot.lt, snapshot.rt,
            snapshot.lx, snapshot.ly, snapshot.rx, snapshot.ry
        ) == 1
    }
    @discardableResult
    func sendKeyScancode(_ scancode: Scancode, pressed: Bool) -> Bool {
        stream_key_scancode(ptr, scancode.scan, scancode.extended ? 1 : 0, pressed ? 1 : 0) == 1
    }
    // 120 is one wheel notch; positive scrolls up and to the right.
    @discardableResult
    func sendScroll(vertical: Int16, horizontal: Int16) -> Bool { stream_scroll(ptr, vertical, horizontal) == 1 }
    // Held keys stay down on the computer only while the interface keeps reporting.
    func inputAlive(_ focused: Bool) { stream_input_alive(ptr, focused ? 1 : 0) }
    let text: Bool
    var mic: Microphone?
    let player: Player?
    weak var model: Model?
    // How the computer lists this device. The number only tells it apart from others with the same name.
    private static var deviceID: String {
        let defaults = UserDefaults.standard
        if let saved = defaults.string(forKey: "deviceID"), UUID(uuidString: saved) != nil {
            return saved.replacingOccurrences(of: "-", with: "")
        }
        let id = UUID().uuidString
        defaults.set(id, forKey: "deviceID")
        return id.replacingOccurrences(of: "-", with: "")
    }
    init(_ ip: String, _ model: Model, registeredAccess: Bool, resuming: Bool, byPassword: Bool = false,
         invitationToSave: String? = nil) {
        self.resuming = resuming
        self.registered = registeredAccess
        self.byPassword = byPassword
        self.invitationToSave = invitationToSave
        self.ip = ip
        self.model = model
        preview = model.preview && !ip.isEmpty
        library = model.library && !ip.isEmpty
        let profile = model.profiles[ip]
        audio = profile.audio ?? model.audio
        absolute = profile.absolute ?? model.absolute
        text = model.text && !ip.isEmpty
        voice = model.voice && !ip.isEmpty
        player = ip.isEmpty ? nil : Player()
        player?.requestKeyframe = { [ptr] in stream_keyframe(ptr) }
        let picture = Picture.stored(.standard).request(economy: UserDefaults.standard.bool(forKey: "economy"),
                                                       screenFPS: UIScreen.main.maximumFramesPerSecond)
        stream_profile(ptr, picture.width, picture.height, picture.fps, picture.kbps)
        if byPassword { stream_device(ptr, UIDevice.current.name, Self.deviceID) }
    }
    deinit { stream_free(ptr) }
    func start(_ token: String) {
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            stream_run(ptr, ip, token, Unmanaged.passUnretained(self).toOpaque()) { ctx, kind, bytes, length in
                let worker = Unmanaged<Worker>.fromOpaque(ctx!).takeUnretainedValue()
                let data = Data(bytes: bytes!, count: Int(length))
                switch kind {
                case 21: return Player.supportsHEVC ? 1 : 0
                case 15: return worker.preview ? 1 : 0
                case 16: return worker.library ? 1 : 0
                case 12: return worker.text ? 1 : 0
                case 10: return worker.voice ? 1 : 0
                case 3: return worker.saveRegistration(data) ? 1 : 0
                case 5: worker.player?.decode(data)
                case 6: if worker.audio { worker.player?.play(data) }
                case 25:
                    if let command = RumbleParser.parse(data) {
                        DispatchQueue.main.async { worker.model?.rumble(worker, command) }
                    }
                default:
                    let value = String(decoding: data, as: UTF8.self)
                    DispatchQueue.main.async { worker.model?.event(worker, kind, value) }
                }
                return 1
            }
            #if DEBUG && targetEnvironment(simulator)
            self.player?.finishProbe()
            #endif
            self.player?.close()
            DispatchQueue.main.async { self.model?.event(self, 0, "") }
        }
    }
}

final class Model: ObservableObject {
    let energy = EnergyRecording()
    let inputBridge = SessionInputController()
    var inputSuppressed = false
    var canAcceptInput: Bool {
        worker != nil && !isPaused && !inputSuppressed && !role.isEmpty && role != "Observador" &&
            UIApplication.shared.applicationState == .active
    }
    var canSendDesktopScancode: Bool {
        canAcceptInput && role == "Desktop"
    }
    func rumble(_ source: Worker, _ command: RumbleCommand) {
        guard source === worker, canAcceptInput else {
            inputBridge.stopRumble()
            return
        }
        inputBridge.playRumble(command)
    }
    private let discovery = Discovery()
    @Published var bonjour: [String] = []
    func refresh() {
        guard worker?.player == nil else { return }
        #if DEBUG && targetEnvironment(simulator)
        if ProcessInfo.processInfo.environment["STREAM_UI_OFFLINE"] == "1" { return }
        #endif
        discovery.change = { [weak self] addresses in self?.bonjour = addresses }
        discovery.start()
        start()
    }
    @Published var profiles = ComputerProfiles()
    @Published var resumeIP: String?
    @Published private(set) var recoveryIP: String?
    @Published private(set) var audioPaused = false
    @Published private(set) var isPaused = false
    private var restoreAudio = false
    func pauseSession() {
        guard !role.isEmpty, !isPaused, worker != nil else { return }
        restoreAudio = !audioPaused && worker?.audio == true
        energy.interrupted()
        isPaused = true
        suspendInput()
        pauseSound()
    }
    func resumeSession() {
        guard isPaused else { return }
        isPaused = false
        if restoreAudio && !needsResume { resumeSound() }
        restoreAudio = false
    }
    private var interrupted = false
    private var needsResume = false
    func interrupt(_ note: Notification) {
        guard let worker, !worker.ip.isEmpty,
              let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
              let type = AVAudioSession.InterruptionType(rawValue: raw) else { return }
        switch type {
        case .began:
            energy.interrupted()
            interrupted = true
            pauseSound()
        case .ended:
            guard interrupted else { return }
            interrupted = false
            let flags = note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0
            if !AVAudioSession.InterruptionOptions(rawValue: flags).contains(.shouldResume) {
                needsResume = true
            } else if !needsResume {
                resumeSound()
            }
        @unknown default: break
        }
    }
    func routeChanged(_ note: Notification) {
        guard let worker, !worker.ip.isEmpty,
              let raw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
              AVAudioSession.RouteChangeReason(rawValue: raw) == .oldDeviceUnavailable else { return }
        needsResume = true
        pauseSound()
    }
    private func pauseSound() {
        worker?.player?.pauseAudio(true)
        worker?.disableMicrophone()
        micState = ""
        audioPaused = worker?.audio == true
    }
    func resumeSound() {
        guard !isPaused, !interrupted, audioPaused,
              (try? AVAudioSession.sharedInstance().setActive(true)) != nil else { return }
        needsResume = false
        audioPaused = false
        worker?.player?.pauseAudio(false)
    }
    func suspendInput() {
        mailbox.suspend()
        inputBridge.neutralize(worker: worker, sendDesktopRelease: role == "Desktop", teardownHaptics: false)
        if let worker {
            worker.active = false
            stream_revoke_capture(worker.ptr, 3)
            worker.disableCamera()
            previewState = ""
            worker.disableMicrophone()
            micState = ""
        }
    }
    private(set) var permissionEpoch = UUID()
    var requestedAccess: [String] {
        var items: [String] = []
        if voice { items.append("Microfone") }
        if preview { items.append("Câmera frontal") }
        if text { items.append("Troca de texto") }
        if library { items.append("Biblioteca") }
        return items
    }
    // Freeze the set being reviewed. A late OS callback must not add another
    // device to a connection that the user already sees on screen.
    func beginReview() -> UUID {
        permissionEpoch = UUID()
        return permissionEpoch
    }
    func clearTemporaryAccess() {
        permissionEpoch = UUID()
        voice = false
        text = false
        library = false
        preview = false
    }
    func background() {
        clearTemporaryAccess()
        if let worker, worker.registeredAccess, saved.contains(worker.ip), !role.isEmpty { resumeIP = worker.ip }
        stop()
        discovery.stop()
    }
    @Published var library = false
    @Published var catalog = AppCatalog()
    func requestApp(_ request: AppCatalog.Request) {
        guard let source = worker, source.library, role == "Desktop", !isPaused,
              UIApplication.shared.applicationState == .active else { return }
        catalog.submit(request) { index, close in
            (close ? stream_close_app(source.ptr, index) : stream_launch(source.ptr, index)) != 0
        }
        if catalog.pending?.id == request.id {
            let id = request.id
            DispatchQueue.main.asyncAfter(deadline: .now() + 45) { [weak self] in
                self?.catalog.expire(id)
            }
        }
    }
    @Published var preview = false
    @Published var previewState = ""
    @Published var text = false
    @Published var mailbox = TextMailbox()
    func canExchange(_ opened: TextMailbox.Access) -> Bool {
        mailbox.access == opened && worker?.text == true && !role.isEmpty && role != "Observador" &&
            !isPaused && UIApplication.shared.applicationState == .active
    }
    func sendText(_ body: String, for opened: TextMailbox.Access) -> Bool {
        guard canExchange(opened), let worker, TextMailbox.valid(body) else { return false }
        return Array(body.utf8).withUnsafeBufferPointer {
            stream_text(worker.ptr, $0.baseAddress, Int32($0.count)) == 1
        }
    }
    @Published var voice = false
    @Published var micState = ""
    @Published var found: [String] = []
    @Published var saved = UserDefaults.standard.stringArray(forKey: "hosts") ?? [] {
        didSet { UserDefaults.standard.set(saved, forKey: "hosts") }
    }
    init() {
        var unique = [String]()
        for ip in saved where !ip.isEmpty && !unique.contains(ip) { unique.append(ip) }
        var skipKeychainSync = false
        #if DEBUG && targetEnvironment(simulator)
        let env = ProcessInfo.processInfo.environment
        if env["STREAM_UI_OFFLINE"] == "1" || env["STREAM_TEST_PAIR"] != nil || env["STREAM_TEST_CLEAN"] != nil {
            skipKeychainSync = true
        }
        #endif
        if !skipKeychainSync {
            for ip in Vault.allSavedHosts() where !unique.contains(ip) {
                unique.append(ip)
            }
        }
        if unique != saved { saved = unique }
    }
    @Published var worker: Worker?
    @Published var code = ""
    @Published var error = ""
    @Published var role = ""
    @Published var bitrate = ""
    @Published var sound = ""
    @Published private(set) var videoTarget: SessionBitrate?
    @Published var rtt = ""
    @Published private(set) var captureInterrupted = false
    @Published var audio = !UserDefaults.standard.bool(forKey: "mute") {
        didSet { UserDefaults.standard.set(!audio, forKey: "mute") }
    }
    @Published var absolute = !UserDefaults.standard.bool(forKey: "relative") {
        didSet { UserDefaults.standard.set(!absolute, forKey: "relative") }
    }
    @Published var codec = ""
    @Published var dimensions = CGSize.zero
    var scanning: Bool { worker?.ip == "" }
    func start(_ address: String = "", token: String = "") {
        connect(address, token: token, registered: token.isEmpty)
    }
    func reconnect() {
        guard let ip = resumeIP else { return }
        guard saved.contains(ip) else {
            resumeIP = nil
            error = "Este registro já foi removido."
            return
        }
        clearTemporaryAccess()
        connect(ip, token: "", registered: true, resuming: true)
    }
    private func connect(_ address: String, token: String, registered: Bool, resuming: Bool = false) {
        stop()
        let ip = address.trimmingCharacters(in: .whitespacesAndNewlines)
        if !ip.isEmpty {
            error = ""
            recoveryIP = nil
        }
        defer { if !ip.isEmpty { clearTemporaryAccess() } }
        var access = token
        if ip.isEmpty { found = [] }
        else if registered {
            switch Vault.lookup(ip) {
            case .stored(let credential):
                access = credential
            case .missing where !saved.contains(ip):
                break // Only first access may start a new approval.
            case .missing:
                resumeIP = nil
                recoveryIP = ip
                error = "O acesso de " + ip + " não está nas Chaves. Remova o registro local para pedir acesso novamente."
                return
            case .unreadable:
                resumeIP = nil
                recoveryIP = ip
                error = "O registro de " + ip + " está ilegível. Remova o registro local para pedir acesso novamente."
                return
            case .unavailable:
                error = "Não foi possível ler as Chaves. Desbloqueie o aparelho e tente novamente."
                return
            }
        }
        var invitationToSave: String?
        if !ip.isEmpty && !registered && !access.isEmpty && !AccessForm.isPassword(access) &&
            Registration.readable(Data(access.utf8)) != nil {
            var isFixture = false
            #if DEBUG && targetEnvironment(simulator)
            let env = ProcessInfo.processInfo.environment
            if env["STREAM_TEST_TOKEN"] != nil || env["STREAM_TEST_PAIR"] != nil || env["STREAM_UI_OFFLINE"] == "1" {
                isFixture = true
            }
            #endif
            if !isFixture { invitationToSave = access }
        }
        let current = Worker(ip, self, registeredAccess: registered && !ip.isEmpty, resuming: resuming,
                             byPassword: !ip.isEmpty && access.hasPrefix("hp:"), invitationToSave: invitationToSave)
        worker = current
        if !ip.isEmpty { resumeIP = nil }
        current.player?.dimensions = { [weak self, weak current] size, codec in
            DispatchQueue.main.async {
                if let current, self?.worker === current { self?.dimensions = size; self?.codec = codec }
            }
        }
        current.start(access)
    }
    private func remember(_ source: Worker) {
        #if DEBUG && targetEnvironment(simulator)
        if ProcessInfo.processInfo.environment["STREAM_TEST_PAIR"] != nil { return }
        #endif
        if source.registeredAccess && !saved.contains(source.ip) { saved.append(source.ip) }
        if let invite = source.invitationToSave, !source.ip.isEmpty {
            if Vault.upsert(Data(invite.utf8), source.ip), !saved.contains(source.ip) {
                saved.append(source.ip)
            }
        }
    }
    func stop() {
        if let worker, worker.registration.close() { remember(worker) }
        energy.finish()
        isPaused = false
        inputSuppressed = false
        restoreAudio = false
        suspendInput()
        inputBridge.stopRumble(teardownEngines: true)
        inputBridge.detachKeyboard()
        interrupted = false
        needsResume = false
        audioPaused = false
        worker?.player?.pauseAudio(true)
        worker?.player?.stop()
        catalog = AppCatalog()
        if let worker { stream_stop(worker.ptr) }
        micState = ""; mailbox = TextMailbox()
        worker = nil
        captureInterrupted = false
        code = ""; role = ""; rtt = ""; bitrate = ""; sound = ""; videoTarget = nil; codec = ""; dimensions = .zero
    }
    func forget(_ ip: String) {
        let result = SecItemDelete(Vault.query(ip) as CFDictionary)
        if result == errSecSuccess || result == errSecItemNotFound {
            saved.removeAll { $0 == ip }
            profiles.save(ComputerProfile(ip:ip))
            let favorites = UserDefaults.standard.string(forKey:"favorites") ?? ""
            let remaining = favorites.split(separator:",").filter { String($0) != ip }
            UserDefaults.standard.set(remaining.joined(separator:","),forKey:"favorites")
            if resumeIP == ip { resumeIP = nil }
            if recoveryIP == ip { recoveryIP = nil; error = "" }
        }
        else { error = "Não foi possível remover o acesso das Chaves." }
    }
    func event(_ source: Worker, _ kind: Int32, _ value: String) {
        guard source === worker else { return }
        switch kind {
        case 0: stop()
        case 1: found.append(value)
        case 2: code = value
        case 4:
            #if DEBUG && targetEnvironment(simulator)
            if let test = ProcessInfo.processInfo.environment["STREAM_TEST_ENERGY"], ["1","csv"].contains(test) { energy.armed = true }
            #endif
            if let player = source.player { energy.start(player) }
            role = value
            if source.library && role != "Desktop" { catalog.authorize(false) }
            #if DEBUG && targetEnvironment(simulator)
            if ProcessInfo.processInfo.environment["STREAM_AUDIO_PROBE"] == "1" {
                runInterruptionProbe(source)
            }
            #endif
            code = ""
            remember(source)
        case 7: rtt = value
        case 20: bitrate = value
        case 26: sound = value
        case 27: captureInterrupted = value == "on"
        case 24:
            if let target = SessionBitrate(value) { videoTarget = target }
        case 22:
            if value == "Observador" {
                mailbox.disable()
                inputBridge.neutralize(worker: source, sendDesktopRelease: role == "Desktop", teardownHaptics: false)
            }
            role = value
        case 23: source.retryable = value == "retry"
        case 8:
            if scanning && !error.isEmpty { return }
            if source.retryable { error = "A conexão caiu. Confira a rede e tente novamente." }
            else if !scanning || bonjour.isEmpty { error = value }
            if source.registeredAccess, role.isEmpty, !saved.contains(source.ip),
               case .stored = Vault.lookup(source.ip) {
                recoveryIP = source.ip
            }
            if source.retryable && source.registeredAccess && (source.resuming || !role.isEmpty) && saved.contains(source.ip) { resumeIP = source.ip }
        case 13: mailbox.authorize(source.text && value == "on")
        case 14:
            if let access = mailbox.access, canExchange(access) { mailbox.receive(value) }
        case 17:
            guard !source.cameraRevoked else { return }
            guard value == "on", source.preview, source.active, UIApplication.shared.applicationState == .active else {
                source.disableCamera()
                previewState = "Prévia indisponível"; return
            }
            let camera = Camera()
            source.camera = camera
            previewState = "Câmera ativa"
            camera.start(source)
        case 19:
            guard source.library else { break }
            catalog.authorize(value == "on")
            if value == "on" {
                DispatchQueue.main.asyncAfter(deadline: .now() + 8) { [weak self, weak source] in
                    guard let self, let source, self.worker === source else { return }
                    self.catalog.checkDelivery()
                }
            }
        case 18:
            if source.library && role == "Desktop" { catalog.receive(value) }
        case 11:
            guard !source.microphoneRevoked else { return }
            guard value == "on", !interrupted, !needsResume, source.voice, source.active, UIApplication.shared.applicationState == .active else {
                source.disableMicrophone()
                micState = "Mic recusado"
                return
            }
            do {
                let mic = Microphone()
                try mic.start(source)
                source.mic = mic
                micState = "Mic ativo"
            } catch {
                source.disableMicrophone()
                micState = "Mic indisponível"
            }
        default: break
        }
    }
}

#if DEBUG && targetEnvironment(simulator)
extension Model {
    // Use only the random Keychain service of this offline UI test.
    func testRegistration(_ scenario: String) {
        let ip = "192.168.1.72"
        let env = ProcessInfo.processInfo.environment
        guard env["STREAM_UI_OFFLINE"] == "1",
              let id = UUID(uuidString:env["STREAM_TEST_PROFILES"] ?? ""),
              Vault.query(ip)[kSecAttrService as String] as? String == "local.stream.test." + id.uuidString else { return }
        switch scenario {
        case "cancelled":
            let source = Worker(ip, self, registeredAccess:true, resuming:false)
            worker = source
            let fixture = Data(("AQ." + String(repeating:"A",count:43)).utf8)
            guard source.saveRegistration(fixture) else { stop(); return }
            stop()
            // Late events from the stopped transport must have no effect.
            event(source, 4, "Desktop")
        case "unreadable":
            guard Vault.save(Data([0xff]),ip) else { return }
            start(ip)
        default: break
        }
    }
}
#endif
