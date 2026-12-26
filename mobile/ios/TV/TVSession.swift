import AVFoundation
import AVKit
import GameController
import MetalKit
import SwiftUI
import UIKit

struct TVSession: View {
    @ObservedObject var model: Model

    var body: some View {
        if let worker = model.worker, let player = worker.player, !model.role.isEmpty {
            ZStack {
                TVStream(model: model, worker: worker, player: player,
                         dimensions: model.dimensions, codec: model.codec, role: model.role)
                    .id(ObjectIdentifier(worker))
                    .ignoresSafeArea()
                VStack(spacing: 16) {
                    if model.dimensions == .zero { ProgressView("Aguardando vídeo…") }
                    Spacer()
                    if model.captureInterrupted {
                        notice("A captura do PC foi interrompida. O Windows pode estar bloqueado ou pedindo autorização.")
                    }
                    if model.audioPaused { notice("Som pausado. Pressione Play/Pause e escolha Retomar áudio.") }
                }
                .allowsHitTesting(false)
            }
            .background(Color.black.ignoresSafeArea())
            .environment(\.colorScheme, .dark)
        } else {
            TVConnecting(model: model)
        }
    }

    private func notice(_ text: String) -> some View {
        Text(text).font(.callout).multilineTextAlignment(.center)
            .padding(24).background(.black.opacity(0.75), in: RoundedRectangle(cornerRadius: 20))
    }
}

private struct TVStream: UIViewControllerRepresentable {
    let model: Model
    let worker: Worker
    let player: Player
    // Passed by value so that SwiftUI calls updateUIViewController when they change.
    let dimensions: CGSize
    let codec: String
    let role: String

    func makeUIViewController(context: Context) -> TVStreamController {
        TVStreamController(model: model, worker: worker, player: player)
    }
    func updateUIViewController(_ controller: TVStreamController, context: Context) {
        controller.update(dimensions: dimensions, codec: codec, role: role)
    }
    static func dismantleUIViewController(_ controller: TVStreamController, coordinator: ()) {
        controller.end()
    }
}

private final class VideoView: MTKView {
    var focusAllowed = true
    override var canBecomeFocused: Bool { focusAllowed }
}

// What the panel shows and asks for.
final class TVPanelModel: ObservableObject {
    @Published var state = PanelState()
    @Published var scrolling = false
    var resume: () -> Void = {}
    var leave: () -> Void = {}
    var toggleSound: () -> Void = {}
}

// While the panel is closed controller input stays out of UIKit: the remote and the game
// controllers belong to the computer. Opening it hands them back to the focus engine.
final class TVStreamController: GCEventViewController {
    private let model: Model
    private let worker: Worker
    private let video: VideoView
    private let panel = TVPanelModel()
    private let remote = SiriRemote()
    private var panelHost: UIViewController?
    // Kept because the window is already gone when the session view is dismantled.
    private weak var display: AVDisplayManager?
    private var timer: Timer?
    private var observers: [NSObjectProtocol] = []
    private var chords: [ObjectIdentifier: ChordHold] = [:]
    private var typing = DeviceInput<GCKeyboard>()
    private var x: Int32 = 0
    private var y: Int32 = 0
    private var keys: UInt8 = 0
    private var menuPressed = false
    private var size = CGSize.zero
    private var codec = ""
    private var ended = false

    init(model: Model, worker: Worker, player: Player) {
        self.model = model
        self.worker = worker
        video = VideoView(frame: .zero, device: player.device)
        super.init(nibName: nil, bundle: nil)
        video.framebufferOnly = false
        video.delegate = player
        video.preferredFramesPerSecond = frameRate
    }
    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    private var frameRate: Int {
        DisplayBudget.fps(economy: false, lowPower: false,
                          thermal: ProcessInfo.processInfo.thermalState.rawValue,
                          chosen: Picture.stored(.standard).fps)
    }

    override var preferredFocusEnvironments: [UIFocusEnvironment] {
        if let panelHost { return [panelHost] }
        return [video]
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        video.frame = view.bounds
        video.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(video)
        controllerUserInteractionEnabled = false
        panel.resume = { [weak self] in self?.closePanel() }
        panel.leave = { [weak self] in self?.leave() }
        panel.toggleSound = { [weak self] in self?.toggleSound() }
        remote.perform = { [weak self] actions in self?.send(actions) }
        remote.openPanel = { [weak self] in self?.openPanel() }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard timer == nil, !ended else { return }
        ScreenAwake.set(.session, true)
        model.inputSuppressed = false
        model.inputBridge.attachKeyboard(model: model)
        remote.attach()
        observe()
        applySound()
        let timer = Timer(timeInterval: 1.0 / 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
        applyDisplayCriteria()
        setNeedsFocusUpdate()
    }

    private func observe() {
        let center = NotificationCenter.default
        func on(_ name: Notification.Name,
                _ action: @escaping @MainActor (TVStreamController, Notification) -> Void) {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                MainActor.assumeIsolated {
                    if let self { action(self, note) }
                }
            })
        }
        on(.GCControllerDidConnect) { me, _ in
            me.remote.attach()
            me.model.inputBridge.controllerConnected(model: me.model)
        }
        on(.GCControllerDidDisconnect) { me, note in
            me.remote.reset()
            me.releaseMouse()
            me.model.inputBridge.controllerDisconnected(note.object as? GCController, worker: me.model.worker)
        }
        on(.GCKeyboardDidConnect) { me, note in
            me.model.inputBridge.keyboardConnected(note.object as? GCKeyboard, model: me.model)
        }
        on(.GCKeyboardDidDisconnect) { me, note in
            me.model.inputBridge.keyboardDisconnected(note.object as? GCKeyboard, model: me.model)
        }
        on(UIApplication.willResignActiveNotification) { me, _ in me.release() }
        on(ProcessInfo.thermalStateDidChangeNotification) { me, _ in
            me.video.preferredFramesPerSecond = me.frameRate
        }
        // The app object resumes the sound after an interruption; keep it muted if asked.
        on(AVAudioSession.interruptionNotification) { me, _ in
            DispatchQueue.main.async { me.applySound() }
        }
    }

    func update(dimensions: CGSize, codec: String, role: String) {
        if role == "Observador" { release() }
        if dimensions != size || codec != self.codec {
            size = dimensions
            self.codec = codec
            applyDisplayCriteria()
        }
    }

    // Ask the television for a mode that matches the stream.
    private func applyDisplayCriteria() {
        guard let manager = view.window?.avDisplayManager, manager.isDisplayCriteriaMatchingEnabled,
              size.width > 0, size.height > 0 else { return }
        var format: CMVideoFormatDescription?
        guard CMVideoFormatDescriptionCreate(allocator: nil,
                codecType: codec == "HEVC" ? kCMVideoCodecType_HEVC : kCMVideoCodecType_H264,
                width: Int32(size.width), height: Int32(size.height), extensions: nil,
                formatDescriptionOut: &format) == noErr, let format else { return }
        display = manager
        manager.preferredDisplayCriteria = AVDisplayCriteria(refreshRate: Float(frameRate),
                                                             formatDescription: format)
    }

    private func tick() {
        let now = ProcessInfo.processInfo.systemUptime
        var held = false
        for controller in GCController.controllers() {
            guard let pad = controller.extendedGamepad else { continue }
            var chord = chords[ObjectIdentifier(controller)] ?? ChordHold()
            if chord.update(pressed: pad.buttonMenu.isPressed && pad.buttonOptions?.isPressed == true, at: now) {
                held = true
            }
            chords[ObjectIdentifier(controller)] = chord
        }
        if held && !panel.state.isOpen { openPanel() }
        guard model.canAcceptInput, model.worker === worker else { return }
        worker.inputAlive(true)
        model.inputBridge.pollPhysicalGamepads(worker: worker)
        remote.tick()
        // W A S D, space, E and F travel with the pointer, as on the phone.
        let sample = typing.sample(GCKeyboard.coalesced.map { [$0] } ?? []) { device in
            var input = HardwareInput()
            guard let keyboard = device.keyboardInput else { return input }
            let bindings: [GCKeyCode] = [.keyW, .keyA, .keyS, .keyD, .spacebar, .keyE, .keyF]
            for (i, key) in bindings.enumerated() where keyboard.button(forKeyCode: key)?.isPressed == true {
                input.keys |= 1 << i
            }
            return input
        }
        if sample.keys != keys {
            keys = sample.keys
            stream_input(worker.ptr, x, y, remote.held, keys, 0)
        }
    }

    private func send(_ actions: [RemoteAction]) {
        guard model.canAcceptInput, model.worker === worker else { return }
        for action in actions {
            switch action {
            case let .pointer(dx, dy, buttons):
                x &+= dx
                y &+= dy
                stream_input(worker.ptr, x, y, buttons, keys, 0)
            case let .scroll(vertical, horizontal):
                worker.sendScroll(vertical: vertical, horizontal: horizontal)
            }
        }
    }

    private func releaseMouse() {
        keys = 0
        guard model.worker === worker, !model.role.isEmpty else { return }
        stream_input(worker.ptr, x, y, 0, 0, 0)
    }

    // Nothing may stay down on the computer.
    private func release() {
        remote.reset()
        typing.reset()
        releaseMouse()
        model.inputBridge.neutralize(worker: model.worker, sendDesktopRelease: model.role == "Desktop",
                                     teardownHaptics: false)
    }

    private func openPanel() {
        guard !ended, panel.state.open() else { return }
        release()
        model.inputSuppressed = true
        remote.active = false
        controllerUserInteractionEnabled = true
        video.focusAllowed = false
        let host = UIHostingController(rootView: TVPanel(model: model, panel: panel, player: worker.player))
        host.view.backgroundColor = .clear
        host.overrideUserInterfaceStyle = .dark
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
        panelHost = host
        setNeedsFocusUpdate()
        updateFocusIfNeeded()
    }

    private func closePanel() {
        _ = panel.state.close()
        guard let host = panelHost else { return }
        panelHost = nil
        host.willMove(toParent: nil)
        host.view.removeFromSuperview()
        host.removeFromParent()
        video.focusAllowed = true
        controllerUserInteractionEnabled = false
        remote.scrolling = panel.scrolling
        remote.active = true
        model.inputSuppressed = false
        setNeedsFocusUpdate()
        updateFocusIfNeeded()
    }

    // The session is always asked to decode the sound, so muting works at any moment.
    private func applySound() {
        guard !model.audioPaused else { return }
        worker.player?.pauseAudio(UserDefaults.standard.bool(forKey: "tvMuted"))
    }

    private func toggleSound() {
        if model.audioPaused {
            UserDefaults.standard.set(false, forKey: "tvMuted")
            model.resumeSound()
        } else {
            UserDefaults.standard.set(!UserDefaults.standard.bool(forKey: "tvMuted"), forKey: "tvMuted")
        }
        applySound()
        panel.objectWillChange.send()
    }

    private func leave() {
        end()
        model.stop()
    }

    func end() {
        guard !ended else { return }
        release()
        ended = true
        timer?.invalidate()
        timer = nil
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        remote.detach()
        model.inputBridge.detachControllers()
        model.inputBridge.releaseGamepads(worker: model.worker)
        model.inputBridge.detachKeyboard()
        model.inputBridge.stopRumble()
        model.inputSuppressed = false
        display?.preferredDisplayCriteria = nil
        ScreenAwake.set(.session, false)
    }

    // Menu never leaves the app during a session. With the panel closed the remote is read through
    // GameController; with it open the panel handles Menu, and this is the fallback.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if presses.contains(where: { $0.type == .menu }) {
            menuPressed = panel.state.isOpen
            return
        }
        super.pressesBegan(presses, with: event)
    }
    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if presses.contains(where: { $0.type == .menu }) {
            if menuPressed && panel.state.back() { closePanel() }
            menuPressed = false
            return
        }
        super.pressesEnded(presses, with: event)
    }
    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if presses.contains(where: { $0.type == .menu }) {
            menuPressed = false
            return
        }
        super.pressesCancelled(presses, with: event)
    }
}
