import GameController

// Wires the Siri Remote (a controller with only the micro profile) to the pure RemoteControl.
// Physical game controllers have the extended profile and go through the GamepadBridge.
final class SiriRemote {
    private var control = RemoteControl()
    private var menu = ButtonTap()
    private var playPause = ButtonTap()
    // False while the panel is open: the system moves the focus then.
    var active = true {
        didSet { if !active { control.reset() } }
    }
    var scrolling: Bool {
        get { control.scrolling }
        set { control.scrolling = newValue }
    }
    // Buttons down on the computer right now.
    var held: UInt8 { control.held }
    var perform: (([RemoteAction]) -> Void)?
    var openPanel: (() -> Void)?

    private static var now: Double { ProcessInfo.processInfo.systemUptime }
    private static var remotes: [GCController] {
        GCController.controllers().filter { $0.extendedGamepad == nil && $0.microGamepad != nil }
    }

    func attach() {
        for controller in Self.remotes {
            guard let pad = controller.microGamepad else { continue }
            pad.reportsAbsoluteDpadValues = true
            pad.allowsRotation = false
            pad.dpad.valueChangedHandler = { [weak self] _, x, y in
                guard let self, active else { return }
                perform?(control.touch(x: Double(x), y: Double(y), at: Self.now))
            }
            pad.buttonA.pressedChangedHandler = { [weak self] _, _, pressed in
                guard let self, active else { return }
                perform?(control.press(pressed, at: Self.now))
            }
            pad.buttonX.pressedChangedHandler = { [weak self] _, _, pressed in
                guard let self else { return }
                if playPause.changed(pressed: pressed, enabled: active) { openPanel?() }
            }
            pad.buttonMenu.pressedChangedHandler = { [weak self] _, _, pressed in
                guard let self else { return }
                if menu.changed(pressed: pressed, enabled: active) { openPanel?() }
            }
        }
    }

    func detach() {
        for controller in Self.remotes {
            guard let pad = controller.microGamepad else { continue }
            pad.dpad.valueChangedHandler = nil
            pad.buttonA.pressedChangedHandler = nil
            pad.buttonX.pressedChangedHandler = nil
            pad.buttonMenu.pressedChangedHandler = nil
        }
        control.reset()
    }

    func tick() {
        if active { perform?(control.tick(at: Self.now)) }
    }

    func reset() { control.reset() }
}
