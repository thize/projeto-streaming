import CoreMotion
import Combine
import SwiftUI
import GameController
import AVFoundation

@main
struct StreamApp: App {
    @StateObject var model = Model()
    @Environment(\.scenePhase) var phase
    var body: some Scene {
        WindowGroup {
            #if DEBUG && targetEnvironment(simulator)
            if ProcessInfo.processInfo.environment["STREAM_UI_CATALOG"] == "1" {
                CatalogFixture()
            } else { liveHome }
            #else
            liveHome
            #endif
        }
    }
    private var liveHome: some View {
        Home(model: model)
                .onReceive(NotificationCenter.default.publisher(for: AVAudioSession.interruptionNotification)
                    .receive(on: RunLoop.main)) { model.interrupt($0) }
                .onReceive(NotificationCenter.default.publisher(for: AVAudioSession.routeChangeNotification)
                    .receive(on: RunLoop.main)) { model.routeChanged($0) }
                .onChange(of: phase) { _, value in
                    if value == .inactive { model.energy.interrupted(); model.suspendInput() }
                    if value == .background { model.background() }
                    if value == .active && model.worker == nil { model.refresh() }
                }
    }
}

private struct ManualConnection: View {
    @Binding var address: String
    @Binding var guest: Bool
    @Binding var invitation: String
    @Binding var adding: Bool
    @Binding var submitAddress: Bool
    @State private var useInvitation = false
    private var validAccess: Bool {
        guard let code = AccessForm.code(invitation,password:guest) else { return false }
        return !useInvitation || !code.isEmpty
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("192.168.1.10 ou IP público", text: $address).keyboardType(.asciiCapable).textInputAutocapitalization(.never).autocorrectionDisabled()
                } header: { Text("IPv4 ou IPv6") } footer: {
                    if !address.isEmpty && !Discovery.validDestination(address) {
                        Text("Confira o IP e a porta. Use um IP local ou público, como 192.168.1.10, 203.0.113.42 ou [fd12::10]:4343.")
                            .foregroundStyle(.red).accessibilityIdentifier("access.invalidIP")
                    }
                }
                Section {
                    Toggle("Entrar com senha", isOn: $guest)
                        .onChange(of: guest) { _,_ in invitation = ""; useInvitation = false }
                    if guest {
                        SecureField("Senha do computador", text: $invitation)
                            .textContentType(.oneTimeCode)
                            .textInputAutocapitalization(.never).autocorrectionDisabled()
                    }
                } footer: {
                    if guest {
                        Text("Use a senha permanente definida no Stream do computador. Este aparelho fica registrado e entra sem senha nas próximas vezes. Com a senha compartilhada de um Mac, o acesso é só para visualizar e nada fica salvo. " + AccessForm.passwordHint)
                    } else if !useInvitation {
                        Text("Se for o primeiro acesso, confirme o código no computador e escolha as permissões. O registro vale até ser removido.")
                    }
                }
                if !guest {
                    Section {
                        DisclosureGroup("Já tenho um convite",isExpanded:$useInvitation) {
                            SecureField("Convite de sessão",text:$invitation)
                                .textContentType(.oneTimeCode).keyboardType(.asciiCapable)
                                .textInputAutocapitalization(.never).autocorrectionDisabled()
                        }
                        .onChange(of:useInvitation) { _, expanded in if !expanded { invitation = "" } }
                    } footer: {
                        if useInvitation {
                            Text(AccessForm.code(invitation,password:false) == nil
                                 ? "Confira o convite. Para usar uma senha, selecione Entrar com senha."
                                 : "Após autenticar, este computador fica salvo no aparelho até você escolher Esquecer.")
                        }
                    }
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle(guest ? "Entrar com senha" : "Adicionar").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement:.cancellationAction) {
                    Button("Cancelar") { invitation = ""; adding = false }
                }
                ToolbarItem(placement:.confirmationAction) {
                    Button("Conectar") {
                        submitAddress = true
                        adding = false
                    }.disabled(!validAccess || !Discovery.validDestination(address))
                }
            }
        }.presentationDetents([.large])
    }
}

struct Home: View {
    @Environment(\.scenePhase) private var phase
    @ObservedObject var model: Model
    @AppStorage("controlOrder") private var order = "0123456"
    @AppStorage("controlHeight") private var height = 46.0
    @AppStorage("videoResolution") private var videoResolution = "auto"
    @AppStorage("videoFps") private var videoFps = 60
    @AppStorage("videoMbps") private var videoMbps = 0
    @AppStorage("economy") private var economy = false
    @AppStorage("streamOverlay") private var defaultOverlay = false
    @AppStorage("favorites") private var favorites = ""
    @State private var address = ""
    @State private var macAddress = ""
    @State private var wakeResult = ""
    @State private var guest = false
    @State private var invitation = ""
    @State private var adding = false
    @State private var submitAddress = false
    @State private var settings = false
    @State private var removing: String?
    @State private var personalizing: ComputerProfile?
    private struct AccessReview: Identifiable {
        let id: UUID
        let ip: String
        let token: String
        let items: [String]
    }
    @State private var review: AccessReview?
    private func requestConnection(_ address: String, token: String = "") {
        guard phase == .active, review == nil else { return }
        let ip = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !ip.isEmpty else { return }
        let items = model.requestedAccess
        if items.isEmpty {
            model.start(ip, token: token)
        } else {
            review = AccessReview(id:model.beginReview(), ip:ip, token:token, items:items)
        }
    }
    private func reviewPage(_ request: AccessReview) -> some View {
        let profile = model.profiles[request.ip]
        return List {
            Section("Computador") {
                if !profile.name.isEmpty { Text(profile.name).font(.headline) }
                Text(request.ip).monospacedDigit().accessibilityIdentifier("review.ip")
            }
            Section {
                ForEach(request.items, id: \.self) { resource in
                    Label(resource, systemImage:"checkmark.circle")
                }
            } header: {
                Text("Recursos desta sessão")
            } footer: {
                Text("O computador também precisa autorizar esses recursos. Cancele para mudar a seleção.")
            }
            Button("Confirmar e conectar") {
                guard phase == .active, review?.id == request.id,
                      request.id == model.permissionEpoch, request.items == model.requestedAccess else { return }
                review = nil
                model.start(request.ip, token:request.token)
            }
            .frame(maxWidth:.infinity, minHeight:44)
            .buttonStyle(.borderedProminent)
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets())
        }
        .navigationTitle("Conferir acessos")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement:.cancellationAction) {
                Button("Cancelar") { review = nil }
            }
        }
    }
    private var quickIP: String? {
        if let resume = model.resumeIP { return resume }
        let saved = Set(model.saved)
        let nearby = Set(model.found + model.bonjour)
        let candidates = hosts.filter { saved.contains($0) }
        return candidates.first { nearby.contains($0) } ?? candidates.first { favorite($0) } ?? model.saved.first
    }
    private var orderedHosts: [String] {
        guard let first = quickIP else { return hosts }
        return [first] + hosts.filter { $0 != first }
    }
    @State private var started = false
    func favorite(_ ip: String) -> Bool { favorites.split(separator: ",").contains(Substring(ip)) }
    var hosts: [String] {
        Set(model.saved + model.found + model.bonjour).sorted {
            favorite($0) == favorite($1) ? $0 < $1 : favorite($0)
        }
    }

    private var savedHosts: [String] {
        let savedSet = Set(model.saved)
        return orderedHosts.filter { savedSet.contains($0) }
    }
    private var discoveredHosts: [String] {
        let savedSet = Set(model.saved)
        return orderedHosts.filter { !savedSet.contains($0) }
    }
    @ViewBuilder
    private func hostRow(_ ip: String) -> some View {
        let profile = model.profiles[ip]
        let nearby = model.found.contains(ip) || model.bonjour.contains(ip)
        ComputerRow(profile: profile, nearby: nearby, registered: model.saved.contains(ip),
                    favorite: favorite(ip), quick: ip == quickIP, resume: ip == model.resumeIP,
                    connect: {
                        if ip == model.resumeIP { model.reconnect() }
                        else { requestConnection(ip) }
                    }, edit: { personalizing = profile })
        .contextMenu {
            if !profile.mac.isEmpty {
                Button("Acordar (Wake-on-LAN)", systemImage: "power") {
                    let mac = profile.mac
                    DispatchQueue.global().async { _ = stream_wake(mac) }
                }
            }
            Button("Entrar com senha", systemImage: "key") {
                address = ip
                invitation = ""
                guest = true
                adding = true
            }
            if model.saved.contains(ip) {
                Button("Esquecer", systemImage:"trash", role:.destructive) { removing = ip }
            }
        }
        .swipeActions(edge: .leading) {
            Button(favorite(ip) ? "Desafixar" : "Favorito") {
                var list = Set(favorites.split(separator: ",").map(String.init))
                if !list.insert(ip).inserted { list.remove(ip) }
                favorites = list.sorted().joined(separator: ",")
            }.tint(.orange)
        }
        .swipeActions {
            if model.saved.contains(ip) {
                Button("Esquecer", role: .destructive) { removing = ip }
            }
        }
        if ip == model.resumeIP {
            VStack(alignment: .leading) {
                Text("Ao reconectar, câmera, microfone, biblioteca e troca de texto ficam desligados.").font(.footnote).foregroundStyle(.secondary)
                Button("Dispensar retomada") { model.resumeIP = nil; model.error = "" }.frame(minHeight:44)
            }
        }
    }

    private var computerList: some View {
        List {
            if !model.error.isEmpty {
                Section {
                    Label(model.error, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
                    if let ip = model.recoveryIP {
                        Button("Remover registro local", role:.destructive) { removing = ip }
                            .frame(minHeight:44).accessibilityIdentifier("access.removeMissing")
                    }
                }
            }
            if !model.requestedAccess.isEmpty {
                Section("Próxima conexão") {
                    VStack(alignment:.leading, spacing:4) {
                        Label(model.requestedAccess.joined(separator:" · "), systemImage:"checkmark.shield")
                            .font(.subheadline).fixedSize(horizontal:false, vertical:true)
                            .accessibilityIdentifier("access.summary")
                        Button("Desativar todos") { model.clearTemporaryAccess() }
                            .buttonStyle(.borderless).frame(minHeight:44)
                            .accessibilityIdentifier("access.clear")
                    }
                }
            }
            if !savedHosts.isEmpty {
                Section {
                    ForEach(savedHosts, id: \.self) { ip in hostRow(ip) }
                } header: {
                    Text("Meus computadores")
                } footer: {
                    Text("Dispositivos conectados ficam salvos permanentemente até você escolher Esquecer.")
                }
            }
            Section {
                Button { adding = true } label: {
                    Label("Adicionar por IP", systemImage: "plus.circle").frame(minHeight: 44)
                }
                if discoveredHosts.isEmpty && savedHosts.isEmpty {
                    Label(model.scanning ? "Buscando na rede local…" : "Nenhum computador encontrado", systemImage: "network")
                        .foregroundStyle(.secondary).padding(.vertical, 6)
                }
                ForEach(discoveredHosts, id: \.self) { ip in hostRow(ip) }
            } header: {
                HStack {
                    Text(savedHosts.isEmpty ? "Rede local" : "Encontrados na rede")
                    Spacer()
                    if model.scanning { ProgressView().controlSize(.small) }
                }
            } footer: {
                Text("Ative o compartilhamento no computador. No primeiro acesso, compare o código nas duas telas.")
            }
        }
        .navigationTitle("Computadores")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            Button("Buscar", systemImage: "arrow.clockwise") { model.refresh() }.disabled(model.scanning)
            Button("Ajustes", systemImage: "gearshape") { settings = true }
        }
        .refreshable { model.refresh() }
    }

    var body: some View {
        NavigationStack {
            if let review { reviewPage(review) }
            else { computerList }
        }
        .confirmationDialog("Remover o registro deste aparelho?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } })) {
            Button("Esquecer computador", role: .destructive) { if let ip = removing { model.forget(ip) } }
        } message: { Text("Para registrar de novo, revogue o acesso também no computador.") }
        .sheet(item:$personalizing) { profile in
            ComputerEditor(profile:profile) { value in
                if model.saved.contains(value.ip) { model.profiles.save(value) }
            }
        }
        .onChange(of: phase) { _, state in
            if state == .background {
                review = nil
                submitAddress = false
                invitation = ""
                guest = false
                adding = false
            }
        }
        .sheet(isPresented: $adding, onDismiss: {
            if submitAddress && phase == .active {
                if let code = AccessForm.code(invitation,password:guest) { requestConnection(address,token:code) }
            }
            submitAddress = false
            invitation = ""
            guest = false
        }) {
            ManualConnection(address: $address, guest: $guest, invitation: $invitation,
                             adding: $adding, submitAddress: $submitAddress)
        }
        .sheet(isPresented: $settings) {
            NavigationStack {
                Form {
                    Section {
                        NavigationLink {
                            PreferenceTransfer(audio:$model.audio, absolute:$model.absolute, order:$order)
                        } label: {
                            Label("Transferir ajustes", systemImage:"arrow.left.arrow.right")
                        }.accessibilityIdentifier("transfer.open")
                        NavigationLink {
                            EnergySettings(measurement:model.energy)
                        } label: {
                            Label("Autonomia",systemImage:"battery.75percent")
                        }.accessibilityIdentifier("energy.open")
                    }
                    Section("Sessão") {
                        Toggle("Ouvir áudio do computador", isOn: $model.audio)
                        Toggle("Overlay de estatísticas na tela", isOn: $defaultOverlay)
                            .accessibilityIdentifier("session.overlay.default")
                        Toggle("Economizar bateria", isOn: $economy)
                        Text("Limita a exibição a 30 quadros por segundo. O app também reduz a taxa quando o sistema economiza energia ou o aparelho aquece.")
                            .font(.footnote).foregroundStyle(.secondary)
                        Toggle("Trocar texto na próxima sessão", isOn: $model.text)
                        Toggle("Biblioteca na próxima sessão", isOn: $model.library)
                            .accessibilityIdentifier("session.library")
                        Toggle("Câmera frontal na próxima sessão", isOn: Binding(get: { model.preview }, set: { enabled in
                            if !enabled { model.preview = false; return }
                            let epoch = model.permissionEpoch
                            AVCaptureDevice.requestAccess(for: .video) { granted in
                                DispatchQueue.main.async {
                                    guard model.permissionEpoch == epoch else { return }
                                    if granted && model.worker?.player == nil { model.preview = true }
                                    if !granted { model.error = "Câmera bloqueada nos Ajustes do sistema." }
                                }
                            }
                        }))
                        Toggle("Microfone na próxima sessão", isOn: Binding(get: { model.voice }, set: { enabled in
                            if !enabled { model.voice = false; return }
                            let epoch = model.permissionEpoch
                            AVAudioApplication.requestRecordPermission { granted in
                                DispatchQueue.main.async {
                                    guard model.permissionEpoch == epoch else { return }
                                    if granted && model.worker?.player == nil { model.voice = true }
                                    if !granted { model.error = "Microfone bloqueado nos Ajustes do sistema." }
                                }
                            }
                        }))
                        Picker("Ponteiro", selection: $model.absolute) {
                            Text("Toque direto").tag(true)
                            Text("Touchpad").tag(false)
                        }
                        Text((model.absolute ? "O clique vai para onde você toca, e deslizar um dedo arrasta. "
                                             : "Deslize um dedo para mover o ponteiro e toque para clicar. Segure e deslize para arrastar. ")
                             + "Deslize com dois dedos para rolar. Toque com dois dedos para o botão direito.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Section {
                        Picker("Resolução", selection: $videoResolution) {
                            Text("Automática (Full HD)").tag("auto")
                            Text("Do computador").tag("computer")
                            Text("HD").tag("hd")
                        }
                        Picker("Quadros por segundo", selection: $videoFps) {
                            Text("30").tag(30)
                            Text("60").tag(60)
                            if UIScreen.main.maximumFramesPerSecond >= 120 { Text("120").tag(120) }
                        }
                        Picker("Taxa de vídeo", selection: $videoMbps) {
                            Text("Automática").tag(0)
                            ForEach([5, 10, 20, 40], id: \.self) { Text("\($0) Mbps").tag($0) }
                        }
                    } header: { Text("Qualidade") } footer: {
                        Text("Vale a partir da próxima sessão com um computador registrado. Economizar bateria pede até 30 quadros por segundo.")
                    }
                    Section("Controles na tela") {
                        Slider(value: $height, in: 44...76, step: 4) { Text("Altura") }
                        Text("Altura dos botões · " + String(Int(height)) + " pt")
                        ForEach(Array(order), id: \.self) { key in
                            Text(controlLabel(key.wholeNumberValue ?? 0))
                        }.onMove { offsets, next in
                            var buttons = Array(order)
                            buttons.move(fromOffsets: offsets, toOffset: next)
                            order = String(buttons)
                        }
                        EditButton()
                        Button("Restaurar controles") { order = "0123456"; height = 46 }
                    }
                    Section {
                        TextField("02:11:22:33:44:55", text: $macAddress).textInputAutocapitalization(.never).autocorrectionDisabled()
                        Button("Acordar computador") {
                            let address = macAddress.trimmingCharacters(in: .whitespacesAndNewlines)
                            DispatchQueue.global().async {
                                let ok = stream_wake(address) == 1
                                DispatchQueue.main.async { wakeResult = ok ? "Pedido enviado. Busque o computador em alguns segundos." : "Confira o endereço MAC e o acesso à rede local." }
                            }
                        }.disabled(macAddress.isEmpty)
                        if !wakeResult.isEmpty { Text(wakeResult).font(.footnote) }
                    } header: { Text("Wake-on-LAN") } footer: { Text("Informe o endereço MAC da placa de rede. O computador precisa aceitar ativação pela rede.") }
                    Section("Transmissão") {
                        LabeledContent("Vídeo", value: Player.supportsHEVC ? "H.264 e HEVC · SDR" : "H.264 · SDR")
                        LabeledContent("Áudio", value: "Opus · Estéreo")
                        LabeledContent("Transporte", value: "QUIC")
                    }
                    if !model.saved.isEmpty {
                        Section("Acessos salvos") {
                            ForEach(model.saved, id: \.self) { ip in
                                Button("Esquecer \(ip)", role: .destructive) { settings = false; removing = ip }
                            }
                        }
                    }
                }.navigationTitle("Ajustes").toolbar { Button("OK") { settings = false } }
            }
        }
        .fullScreenCover(isPresented: Binding(get: { model.worker != nil && !model.scanning }, set: { if !$0 { model.stop() } })) {
            SessionView(model: model)
        }
        .onAppear {
            guard !started else { return }
            started = true
            #if DEBUG && targetEnvironment(simulator)
            let env = ProcessInfo.processInfo.environment
            if env["STREAM_UI_OFFLINE"] == "1" {
                if let scenario = env["STREAM_UI_REGISTRATION"] { model.testRegistration(scenario) }
                return
            }
            if env["STREAM_TEST_CLEAN"]?.hasPrefix("local.stream.test.") == true { SecItemDelete(Vault.query("127.0.0.1") as CFDictionary) }
            if env["STREAM_TEST_PAIR"]?.hasPrefix("local.stream.test.") == true,
               let seed = env["STREAM_TEST_SEED"] {
                guard Vault.save(Data(seed.utf8), "127.0.0.1") else { return }
                if env["STREAM_TEST_START_HOME"] == "1" { return }
                model.start("127.0.0.1", token: env["STREAM_TEST_TOKEN"] ?? "")
                return
            }
            if env["STREAM_TEST_PAIR"] != nil { model.start("127.0.0.1", token: env["STREAM_TEST_TOKEN"] ?? ""); return }
            if env["STREAM_TEST_TEXT"] == "1" { model.text = true }
            if let token = env["STREAM_TEST_TOKEN"] { model.start(env["STREAM_TEST_IPV6"] == "1" ? "::1" : "127.0.0.1", token: token); return }
            #endif
            model.refresh()
        }
    }
}

func controlLabel(_ i: Int) -> String { ["W","A","S","D","␣","E","F"][i] }

struct SessionView: View {
    @AppStorage("controlOrder") private var order = "0123456"
    @AppStorage("controlHeight") private var height = 46.0
    @ObservedObject var model: Model
    @AppStorage("economy") private var economy = false
    @AppStorage("videoFps") private var videoFps = 60
    @AppStorage("streamOverlay") private var defaultOverlay = false
    @State private var thermal = ProcessInfo.processInfo.thermalState.rawValue
    @State private var lowPower = ProcessInfo.processInfo.isLowPowerModeEnabled
    private var fps: Int {
        return DisplayBudget.fps(economy:economy,lowPower:lowPower,thermal:thermal,chosen:videoFps)
    }
    private var direct: Bool { model.worker?.absolute ?? model.absolute }
    @State private var x: Int32 = 0
    @State private var y: Int32 = 0
    @State private var padEpoch = 0
    @State private var immersive = false
    @State private var buttons: UInt8 = 0
    @State private var keys: UInt8 = 0
    @State private var motion = CMMotionManager()
    @State private var aiming = false
    @State private var reading = 0.0
    @State private var diagnostics = false
    @State private var controls = false
    @State private var virtualGamepad = false
    @State private var virtualButtons: UInt16 = 0
    @State private var virtualLT = false
    @State private var virtualRT = false
    func stopAiming() {
        motion.stopGyroUpdates()
        reading = 0
        aiming = false
    }
    @State private var typing = DeviceInput<GCKeyboard>()
    private func updateInputSuppression() {
        model.inputSuppressed = editing || browsing || phase != .active
    }
    private func clearVirtualGamepad() {
        virtualButtons = 0
        virtualLT = false
        virtualRT = false
        model.inputBridge.releaseVirtualGamepad(worker: model.worker)
    }
    private func readHardware() -> HardwareInput {
        var nextTyping = typing
        let physical = nextTyping.sample(GCKeyboard.coalesced.map { [$0] } ?? []) { device in
            var sample = HardwareInput()
            guard let keyboard = device.keyboardInput else { return sample }
            let bindings: [GCKeyCode] = [.keyW,.keyA,.keyS,.keyD,.spacebar,.keyE,.keyF]
            for (i,k) in bindings.enumerated() where keyboard.button(forKeyCode:k)?.isPressed == true {
                sample.keys |= 1 << i
            }
            return sample
        }
        if nextTyping != typing { typing = nextTyping }
        return physical
    }
    func pollInput() {
        guard phase == .active, !model.isPaused, !editing, !browsing, model.role != "Observador", !model.role.isEmpty, let worker = model.worker else { return }
        worker.inputAlive(true)
        model.inputBridge.pollPhysicalGamepads(worker: worker)
        let sample = readHardware()
        var moved = false
        if !direct, model.role == "Desktop" {
            if aiming, let sample = motion.gyroData {
                let dt = min(0.06, max(0,sample.timestamp-reading))
                let rate = sample.rotationRate
                if reading > 0, rate.x.isFinite, rate.y.isFinite {
                    x &-= Int32(min(96,max(-96,rate.y*dt*600)))
                    y &-= Int32(min(96,max(-96,rate.x*dt*600)))
                    moved = dt > 0
                }
                reading = sample.timestamp
            }
            if sample.dx != 0 || sample.dy != 0 {
                x &+= sample.dx
                y &+= sample.dy
                moved = true
            }
        }
        if moved || keys != 0 || buttons != 0 || previousHeld != 0 || sample.keys != 0 || sample.clicks != 0 {
            send(sample)
        }
    }
    @State private var browsing = false
    @State private var editor: TextMailbox.Access?
    private var editing: Bool { editor != nil }
    @Environment(\.scenePhase) private var phase
    @State private var previousHeld: UInt8 = 0
    let tick = Timer.publish(every: 0.04, on: .main, in: .common).autoconnect()
    func send(_ input: HardwareInput? = nil) {
        guard phase == .active, !model.isPaused, !editing, !browsing, model.role != "Observador", let worker = model.worker, !model.role.isEmpty else { return }
        let hardware = input ?? readHardware()
        let held = keys | hardware.keys
        let clicks = buttons | hardware.clicks
        previousHeld = held | clicks
        stream_input(worker.ptr, x, y, clicks, held, direct ? 1 : 0)
    }
    private func scroll(_ turn: ScrollStroke.Turn) -> Bool {
        guard phase == .active, model.canSendDesktopScancode, let worker = model.worker else { return false }
        return worker.sendScroll(vertical:turn.vertical, horizontal:turn.horizontal)
    }
    func neutralize() {
        typing.reset()
        padEpoch &+= 1
        keys = 0; buttons = 0; previousHeld = 0
        virtualButtons = 0; virtualLT = false; virtualRT = false
        model.inputBridge.neutralize(worker: model.worker, sendDesktopRelease: model.role == "Desktop", teardownHaptics: false)
        if let worker = model.worker, !model.role.isEmpty {
            stream_input(worker.ptr, x, y, 0, 0, direct ? 1 : 0)
        }
    }
    private func pause() {
        neutralize()
        stopAiming()
        controls = false
        virtualGamepad = false
        clearVirtualGamepad()
        diagnostics = false
        immersive = false
        model.pauseSession()
    }
    // The wrapper appears and disappears once per session; the Group's branches swap on pause and focus loss.
    var body: some View {
        ZStack { sessionContent }
            .onAppear { ScreenAwake.set(.session, phase == .active && !model.isPaused) }
            .onChange(of: phase) { _, state in ScreenAwake.set(.session, state == .active && !model.isPaused) }
            .onChange(of: model.isPaused) { _, paused in ScreenAwake.set(.session, phase == .active && !paused) }
            .onDisappear {
                ScreenAwake.set(.session, false)
                model.inputBridge.detachControllers()
                model.inputBridge.releaseGamepads(worker: model.worker)
            }
    }
    private var sessionContent: some View {
        Group {
            if phase != .active {
                Color.black.ignoresSafeArea()
            } else if model.isPaused {
                PausedSession(model:model)
            } else {
                liveSession
            }
        }
        .preferredColorScheme(.dark)
        .statusBarHidden(immersive)
        .persistentSystemOverlays(immersive ? .hidden : .automatic)
        .onAppear {
            diagnostics = defaultOverlay
            updateInputSuppression()
            model.inputBridge.attachKeyboard(model: model)
        }
        .onChange(of:phase) { _, state in
            updateInputSuppression()
            if state != .active { stopAiming(); neutralize() }
        }
        .onDisappear {
            model.inputSuppressed = true
            stopAiming()
            neutralize()
            model.inputBridge.detachKeyboard()
            model.inputBridge.stopRumble()
        }
        .onReceive(NotificationCenter.default.publisher(for: .GCKeyboardDidConnect).receive(on: RunLoop.main)) { note in
            model.inputBridge.keyboardConnected(note.object as? GCKeyboard, model: model)
        }
        .onReceive(NotificationCenter.default.publisher(for: .GCKeyboardDidDisconnect).receive(on: RunLoop.main)) { note in
            model.inputBridge.keyboardDisconnected(note.object as? GCKeyboard, model: model)
        }
        .onReceive(NotificationCenter.default.publisher(for: .GCControllerDidConnect).receive(on: RunLoop.main)) { _ in
            model.inputBridge.controllerConnected(model: model)
        }
        .onReceive(NotificationCenter.default.publisher(for: .GCControllerDidDisconnect).receive(on: RunLoop.main)) { note in
            model.inputBridge.controllerDisconnected(note.object as? GCController, worker: model.worker)
        }
    }
    private var liveSession: some View {
        VStack(spacing: 0) {
            if !immersive || model.role.isEmpty {
            HStack(spacing: 4) {
                VStack(alignment:.leading) {
                    Text(model.profiles[model.worker?.ip ?? ""].title).font(.subheadline.monospacedDigit())
                    if !model.bitrate.isEmpty { Text(model.bitrate).font(.caption2.monospacedDigit()).foregroundStyle(.secondary) }
                }.lineLimit(1).minimumScaleFactor(0.75)
                Spacer()
                if !model.rtt.isEmpty {
                    Button("\(model.rtt) ms") { diagnostics.toggle() }.font(.caption.monospacedDigit())
                        .accessibilityIdentifier("session.metrics")
                }
                if model.role == "Observador" {
                    Label("Observador",systemImage:"eye").font(.caption)
                } else if !model.role.isEmpty {
                    if let access = model.mailbox.access {
                        Button("Trocar texto", systemImage: model.mailbox.pending == nil ? "doc.on.clipboard" : "envelope.badge") {
                            neutralize(); editor = access
                        }.labelStyle(.iconOnly).frame(minWidth: 44, minHeight: 44)
                    }
                    Button("Controles", systemImage: "gamecontroller") { controls.toggle(); keys = 0; send() }
                        .labelStyle(.iconOnly).frame(minWidth: 44, minHeight: 44)
                }
                if !model.role.isEmpty {
                    Button("Pausar neste aparelho",systemImage:"pause.fill") { pause() }
                        .labelStyle(.iconOnly).frame(minWidth:44,minHeight:44)
                    Button("Tela cheia",systemImage:"arrow.up.left.and.arrow.down.right") {
                        neutralize(); controls = false; virtualGamepad = false; clearVirtualGamepad(); immersive = true
                    }.labelStyle(.iconOnly).frame(minWidth:44,minHeight:44)
                }
                Button(model.role.isEmpty ? "Cancelar" : "Sair") { model.stop() }.frame(minHeight: 44)
            }.padding(.horizontal)
            }
            if !model.catalog.names.isEmpty || !model.previewState.isEmpty {
                HStack {
                    if !model.catalog.names.isEmpty {
                        Button {
                            stopAiming()
                            neutralize()
                            browsing = true
                        } label: {
                            Label("Aplicativos", systemImage: "square.grid.2x2").frame(minHeight: 44)
                        }
                        if model.catalog.pending != nil { ProgressView() }
                    }
                    if model.worker?.camera != nil {
                        Button("Desligar câmera", systemImage: "video.fill") {
                            model.worker?.disableCamera()
                            model.previewState = ""
                        }.foregroundStyle(.orange)
                    } else if !model.previewState.isEmpty { Text(model.previewState).font(.caption) }
                }.padding(6)
            }
            if let notice = model.catalog.availability.notice {
                Text(notice).font(.caption).foregroundStyle(.secondary)
                    .multilineTextAlignment(.center).padding(.horizontal)
                    .accessibilityIdentifier("catalog.notice")
            }
            if model.captureInterrupted {
                Text("A captura do PC foi interrompida. O Windows pode estar bloqueado ou pedindo autorização.")
                    .font(.caption).foregroundStyle(.orange)
                    .multilineTextAlignment(.center).padding(.horizontal)
                    .accessibilityIdentifier("session.capture")
            }
            if model.mailbox.refused { Text("Texto recusado pelo computador").font(.caption) }
            if model.audioPaused {
                Button("Retomar áudio", systemImage: "speaker.wave.2") { model.resumeSound() }
                    .frame(minHeight: 44)
            }
            if !model.micState.isEmpty {
                if model.worker?.mic != nil {
                    Button("Microfone ativo · Desligar", systemImage: "mic.fill") {
                        model.worker?.disableMicrophone()
                        model.micState = ""
                    }.foregroundStyle(.orange).padding(6)
                } else { Text(model.micState).font(.caption) }
            }
            if !model.role.isEmpty, let player = model.worker?.player {
                GeometryReader { geo in
                    let video = Surface(player: player, fps: fps).contentShape(Rectangle())
                    Group {
                        if direct {
                            video.overlay {
                                DirectSurface(video:model.dimensions, scroll:scroll) { point, pressed in
                                    x = point.x
                                    y = point.y
                                    buttons = pressed
                                    send()
                                }.id(padEpoch)
                            }
                        } else {
                            video.overlay {
                                RemoteTouchpad(video:model.dimensions, scroll:scroll) { input in
                                    x &+= input.dx
                                    y &+= input.dy
                                    buttons = input.clicks
                                    send()
                                }.id(padEpoch)
                            }
                        }
                    }
                    .allowsHitTesting(model.role != "Observador")
                    .onChange(of:geo.size) { _,_ in neutralize() }
                    .onChange(of:model.dimensions) { old,_ in if direct && old != .zero { neutralize() } }
                    if diagnostics {
                        StreamOverlayView(
                            player: player,
                            codec: model.codec,
                            dimensions: model.dimensions,
                            bitrate: model.bitrate,
                            sound: model.sound,
                            rtt: model.rtt,
                            fpsLimit: fps,
                            thermal: thermal,
                            videoTarget: model.videoTarget,
                            measurement: model.energy
                        )
                        .padding(8)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    }
                    if immersive {
                        Button("Mostrar barra da sessão",systemImage:"arrow.down.right.and.arrow.up.left") {
                            neutralize(); immersive = false
                        }.labelStyle(.iconOnly).foregroundStyle(.white)
                            .frame(width:44,height:44).background(.black.opacity(0.6),in:Circle()).padding(6)
                            .frame(maxWidth:.infinity,maxHeight:.infinity,alignment:.topTrailing)
                    }
                    if model.dimensions == .zero { ProgressView("Aguardando vídeo…").frame(maxWidth: .infinity, maxHeight: .infinity) }
                }
                if controls && model.role != "Observador" {
                    HStack(spacing: 12) {
                        if !direct && model.role == "Desktop" && motion.isGyroAvailable {
                            Button(aiming ? "Desligar giroscópio" : "Usar giroscópio") {
                                if aiming { stopAiming() }
                                else { motion.gyroUpdateInterval = 0.025; motion.startGyroUpdates(); aiming = true }
                            }.font(.caption).frame(minHeight: 32)
                        }
                        Button(virtualGamepad ? "Ocultar gamepad" : "Gamepad") {
                            virtualGamepad.toggle()
                            if virtualGamepad { model.inputBridge.attachVirtualGamepad(worker: model.worker) }
                            else { clearVirtualGamepad() }
                        }
                        .font(.caption)
                        .frame(minHeight: 32)
                        .accessibilityIdentifier("session.gamepad.toggle")
                    }.padding(.top, 4)
                    if virtualGamepad {
                        let padHeight = max(44.0, height)
                        VStack(spacing: 5) {
                            HStack(spacing: 5) {
                                HoldKey(name: "LB", held: virtualButtons & GamepadButton.lb != 0, label: "Botão LB", identifier: "gamepad.LB") { pressed in
                                    guard model.canAcceptInput, let worker = model.worker else { return }
                                    if pressed { virtualButtons |= GamepadButton.lb } else { virtualButtons &= ~GamepadButton.lb }
                                    model.inputBridge.setVirtualButton(GamepadButton.lb, down: pressed, worker: worker)
                                }.frame(maxWidth: .infinity).frame(height: padHeight)
                                HoldKey(name: "LT", held: virtualLT, label: "Gatilho LT", identifier: "gamepad.LT") { pressed in
                                    guard model.canAcceptInput, let worker = model.worker else { return }
                                    virtualLT = pressed
                                    model.inputBridge.setVirtualTrigger(left: true, down: pressed, worker: worker)
                                }.frame(maxWidth: .infinity).frame(height: padHeight)
                                HoldKey(name: "RT", held: virtualRT, label: "Gatilho RT", identifier: "gamepad.RT") { pressed in
                                    guard model.canAcceptInput, let worker = model.worker else { return }
                                    virtualRT = pressed
                                    model.inputBridge.setVirtualTrigger(left: false, down: pressed, worker: worker)
                                }.frame(maxWidth: .infinity).frame(height: padHeight)
                                HoldKey(name: "RB", held: virtualButtons & GamepadButton.rb != 0, label: "Botão RB", identifier: "gamepad.RB") { pressed in
                                    guard model.canAcceptInput, let worker = model.worker else { return }
                                    if pressed { virtualButtons |= GamepadButton.rb } else { virtualButtons &= ~GamepadButton.rb }
                                    model.inputBridge.setVirtualButton(GamepadButton.rb, down: pressed, worker: worker)
                                }.frame(maxWidth: .infinity).frame(height: padHeight)
                            }
                            HStack(spacing: 5) {
                                ForEach([("A", GamepadButton.a), ("B", GamepadButton.b), ("X", GamepadButton.x), ("Y", GamepadButton.y)], id: \.0) { label, bit in
                                    HoldKey(name: label, held: virtualButtons & bit != 0, label: "Botão " + label, identifier: "gamepad." + label) { pressed in
                                        guard model.canAcceptInput, let worker = model.worker else { return }
                                        if pressed { virtualButtons |= bit } else { virtualButtons &= ~bit }
                                        model.inputBridge.setVirtualButton(bit, down: pressed, worker: worker)
                                    }.frame(maxWidth: .infinity).frame(height: padHeight)
                                }
                            }
                        }.padding(.horizontal, 8).padding(.top, 4)
                    }
                    HStack(spacing: 5) {
                        ForEach(order.compactMap { $0.wholeNumberValue }.filter { $0 < 7 }, id: \.self) { i in
                            HoldKey(name:controlLabel(i),held:keys & (1<<i) != 0) { pressed in
                                if pressed { keys |= 1<<i } else { keys &= ~(1<<i) }
                                send()
                            }.frame(maxWidth:.infinity).frame(height:height)
                        }
                    }.padding(8)
                }
            } else {
                Spacer()
                if model.code.isEmpty { ProgressView("Conectando…") }
                else {
                    Text("Compare o código").font(.title2.bold())
                    Text(model.code).font(.system(size: 46, weight: .medium, design: .monospaced)).padding()
                    Text("Autorize no computador somente se os números coincidirem. O pedido expira em 60 segundos.")
                        .multilineTextAlignment(.center).foregroundStyle(.secondary).padding()
                }
                Spacer()
            }
        }
        .onChange(of: model.role) { _, role in
            if role == "Observador" || role == "Controle" { immersive = false; controls = false; virtualGamepad = false; neutralize(); clearVirtualGamepad() }
        }
        .onChange(of: controls) { _, shown in
            if !shown {
                stopAiming()
                virtualGamepad = false
                clearVirtualGamepad()
            }
        }
        .onChange(of: editing) { _, shown in
            updateInputSuppression()
            if shown { stopAiming(); neutralize() }
        }
        .onChange(of: browsing) { _, shown in
            updateInputSuppression()
            if shown { stopAiming(); neutralize() }
        }
        .sheet(isPresented: $browsing) {
            CatalogPanel(catalog: model.catalog, submit: model.requestApp)
        }
        .onChange(of: model.mailbox.access) { _, access in
            if editor != access { editor = nil }
        }
        .sheet(item: $editor) { TextExchange(model: model, opened: $0) }
        .onReceive(NotificationCenter.default.publisher(for:ProcessInfo.thermalStateDidChangeNotification)) { _ in
            thermal = ProcessInfo.processInfo.thermalState.rawValue
        }
        .onReceive(NotificationCenter.default.publisher(for:.NSProcessInfoPowerStateDidChange)) { _ in
            lowPower = ProcessInfo.processInfo.isLowPowerModeEnabled
        }
        .onReceive(tick) { _ in pollInput() }
    }
}

private struct PausedSession: View {
    @ObservedObject var model: Model
    var body: some View {
        ZStack {
            Color(red:0.065,green:0.075,blue:0.13).ignoresSafeArea()
            GeometryReader { geometry in
                let compact = geometry.size.height < 430
                let actions = compact ? AnyLayout(HStackLayout(spacing:28)) : AnyLayout(VStackLayout(spacing:16))
                ScrollView {
                    VStack(spacing:compact ? 8 : 16) {
                        Image(systemName:"pause.circle.fill").font(.system(size:compact ? 32 : 44))
                            .foregroundStyle(Color(red:1,green:0.73,blue:0.61)).accessibilityHidden(true)
                        Text("Pausa neste aparelho").font(.title2.bold())
                        Text("O computador continua transmitindo. A imagem, o som e os controles estão suspensos aqui.")
                        Text("A câmera e o microfone ficam desligados até uma nova sessão.")
                            .foregroundStyle(.secondary).font(.callout)
                        actions {
                            Button("Retomar sessão",systemImage:"play.fill") { model.resumeSession() }
                                .buttonStyle(.borderedProminent).controlSize(.large)
                                .tint(Color(red:1,green:0.73,blue:0.61)).foregroundStyle(.black)
                            Button("Sair",role:.destructive) { model.stop() }.frame(minHeight:44)
                        }
                    }.multilineTextAlignment(.center).padding(compact ? 14 : 24).frame(maxWidth:compact ? 550 : 420)
                        .frame(maxWidth:.infinity,minHeight:geometry.size.height)
                }.scrollBounceBehavior(.basedOnSize)
            }
        }
    }
}
