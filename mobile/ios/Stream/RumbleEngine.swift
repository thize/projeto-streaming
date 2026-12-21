import CoreHaptics
import Foundation
import GameController

// Main-thread CoreHaptics / GCDeviceHaptics rumble playback (capped at 500 ms)
// plus physical GameController / GCKeyboard bridge for stream_gamepad and stream_key_scancode.

final class RumbleEngine {
    private final class SlotHaptics {
        weak var controller: GCController?
        let engine: CHHapticEngine
        var player: CHHapticPatternPlayer?
        var stopTask: DispatchWorkItem?

        init(controller: GCController?, engine: CHHapticEngine) {
            self.controller = controller
            self.engine = engine
        }
    }

    private var controllerSlots: [UInt8: SlotHaptics] = [:]
    private var deviceFallback: SlotHaptics?

    func play(_ command: RumbleCommand, controller: GCController?) {
        stop(slot: command.slot, detachEngine: false)
        guard command.duration > 0, command.intensity > 0 else { return }
        let duration = min(command.duration, RumbleParser.maxDurationSeconds)
        guard let target = resolveTarget(slot: command.slot, controller: controller) else { return }
        if target !== deviceFallback {
            stopEntry(deviceFallback)
        }
        do {
            try target.engine.start()
            let parameters = [
                CHHapticEventParameter(parameterID: .hapticIntensity, value: command.intensity),
                CHHapticEventParameter(parameterID: .hapticSharpness, value: command.sharpness),
            ]
            let pulse = CHHapticEvent(
                eventType: .hapticContinuous,
                parameters: parameters,
                relativeTime: 0,
                duration: duration
            )
            let pattern = try CHHapticPattern(events: [pulse], parameters: [])
            let player = try target.engine.makePlayer(with: pattern)
            target.player = player
            try player.start(atTime: CHHapticTimeImmediate)
            let task = DispatchWorkItem { [weak self, weak target] in
                guard let self, let target else { return }
                self.stopEntry(target)
            }
            target.stopTask = task
            DispatchQueue.main.asyncAfter(deadline: .now() + duration, execute: task)
        } catch {
            stopEntry(target)
            dropEngine(slot: command.slot, target: target)
        }
    }

    func stop(slot: UInt8, detachEngine: Bool = false) {
        if let entry = controllerSlots[slot] {
            stopEntry(entry)
            if detachEngine {
                entry.engine.stop(completionHandler: nil)
                controllerSlots.removeValue(forKey: slot)
            }
        }
        stopEntry(deviceFallback)
    }

    func stopAll(teardownEngines: Bool = false) {
        for entry in controllerSlots.values {
            stopEntry(entry)
            if teardownEngines {
                entry.engine.stop(completionHandler: nil)
            }
        }
        if teardownEngines {
            controllerSlots.removeAll()
        }
        if let fallback = deviceFallback {
            stopEntry(fallback)
            if teardownEngines {
                fallback.engine.stop(completionHandler: nil)
                deviceFallback = nil
            }
        }
    }

    private func resolveTarget(slot: UInt8, controller: GCController?) -> SlotHaptics? {
        if let controller, let haptics = controller.haptics {
            if let existing = controllerSlots[slot] {
                if existing.controller === controller {
                    return existing
                }
                stopEntry(existing)
                existing.engine.stop(completionHandler: nil)
                controllerSlots.removeValue(forKey: slot)
            }
            if let engine = haptics.createEngine(withLocality: .default) {
                let entry = SlotHaptics(controller: controller, engine: engine)
                configureLifecycle(engine, slot: slot, entry: entry)
                controllerSlots[slot] = entry
                return entry
            }
        }
        guard CHHapticEngine.capabilitiesForHardware().supportsHaptics else { return nil }
        if let existing = deviceFallback {
            return existing
        }
        guard let engine = try? CHHapticEngine() else { return nil }
        let entry = SlotHaptics(controller: nil, engine: engine)
        configureLifecycle(engine, slot: nil, entry: entry)
        deviceFallback = entry
        return entry
    }

    private func configureLifecycle(_ engine: CHHapticEngine, slot: UInt8?, entry: SlotHaptics) {
        engine.stoppedHandler = { [weak self, weak entry] _ in
            DispatchQueue.main.async {
                guard let self, let entry else { return }
                self.stopEntry(entry)
                if let slot { self.dropEngine(slot: slot, target: entry) }
                else if self.deviceFallback === entry { self.deviceFallback = nil }
            }
        }
        engine.resetHandler = { [weak self, weak entry] in
            DispatchQueue.main.async {
                guard let self, let entry else { return }
                self.stopEntry(entry)
                if let slot { self.dropEngine(slot: slot, target: entry) }
                else if self.deviceFallback === entry { self.deviceFallback = nil }
            }
        }
    }

    private func stopEntry(_ entry: SlotHaptics?) {
        guard let entry else { return }
        entry.stopTask?.cancel()
        entry.stopTask = nil
        try? entry.player?.stop(atTime: CHHapticTimeImmediate)
        entry.player = nil
    }

    private func dropEngine(slot: UInt8, target: SlotHaptics) {
        if controllerSlots[slot] === target {
            controllerSlots.removeValue(forKey: slot)
        } else if deviceFallback === target {
            deviceFallback = nil
        }
    }
}

final class SessionInputController {
    private var gamepadSlots = GamepadSlots<GCController>()
    private var heldScancodes = HeldScancodes()
    private let rumbleEngine = RumbleEngine()
    private weak var attachedKeyboard: GCKeyboard?

    static func readExtendedGamepad(_ g: GCExtendedGamepad) -> RawGamepadState {
        var buttons: UInt16 = 0
        if g.dpad.up.isPressed { buttons |= GamepadButton.dpadUp }
        if g.dpad.down.isPressed { buttons |= GamepadButton.dpadDown }
        if g.dpad.left.isPressed { buttons |= GamepadButton.dpadLeft }
        if g.dpad.right.isPressed { buttons |= GamepadButton.dpadRight }
        if g.buttonMenu.isPressed { buttons |= GamepadButton.start }
        if g.buttonOptions?.isPressed == true { buttons |= GamepadButton.back }
        if g.leftThumbstickButton?.isPressed == true { buttons |= GamepadButton.lThumb }
        if g.rightThumbstickButton?.isPressed == true { buttons |= GamepadButton.rThumb }
        if g.leftShoulder.isPressed { buttons |= GamepadButton.lb }
        if g.rightShoulder.isPressed { buttons |= GamepadButton.rb }
        if g.buttonHome?.isPressed == true { buttons |= GamepadButton.guide }
        if g.buttonA.isPressed { buttons |= GamepadButton.a }
        if g.buttonB.isPressed { buttons |= GamepadButton.b }
        if g.buttonX.isPressed { buttons |= GamepadButton.x }
        if g.buttonY.isPressed { buttons |= GamepadButton.y }
        return RawGamepadState(
            buttons: buttons,
            leftTrigger: g.leftTrigger.value,
            rightTrigger: g.rightTrigger.value,
            leftX: g.leftThumbstick.xAxis.value,
            leftY: g.leftThumbstick.yAxis.value,
            rightX: g.rightThumbstick.xAxis.value,
            rightY: g.rightThumbstick.yAxis.value
        )
    }

    func pollPhysicalGamepads(worker: Worker) {
        let controllers = GCController.controllers().filter { $0.extendedGamepad != nil }
        let update = gamepadSlots.syncPhysical(controllers) { controller in
            guard let pad = controller.extendedGamepad else { return RawGamepadState() }
            return Self.readExtendedGamepad(pad)
        }
        for slot in update.detachedSlots {
            rumbleEngine.stop(slot: slot, detachEngine: true)
        }
        for snapshot in update.snapshots {
            worker.sendGamepad(snapshot)
        }
    }

    func controllerDisconnected(_ controller: GCController?, worker: Worker?, canSend: Bool) {
        guard let controller, let removed = gamepadSlots.disconnect(controller) else { return }
        rumbleEngine.stop(slot: removed.slot, detachEngine: true)
        if canSend {
            worker?.sendGamepad(removed.snapshot)
        }
    }

    func setVirtualButton(_ bit: UInt16, down: Bool, worker: Worker?) {
        guard let snapshot = gamepadSlots.virtualButton(bit, down: down) else { return }
        worker?.sendGamepad(snapshot)
    }

    func setVirtualTrigger(left: Bool, down: Bool, worker: Worker?) {
        guard let snapshot = gamepadSlots.virtualTrigger(left: left, down: down) else { return }
        worker?.sendGamepad(snapshot)
    }

    func releaseVirtualGamepad(worker: Worker?) {
        guard let neutral = gamepadSlots.releaseVirtual() else { return }
        rumbleEngine.stop(slot: neutral.slot, detachEngine: false)
        worker?.sendGamepad(neutral)
    }

    func playRumble(_ command: RumbleCommand) {
        let controller = gamepadSlots.device(forSlot: command.slot)
        rumbleEngine.play(command, controller: controller)
    }

    func stopRumble(teardownEngines: Bool = false) {
        rumbleEngine.stopAll(teardownEngines: teardownEngines)
    }

    func attachKeyboard(model: Model) {
        keyboardConnected(GCKeyboard.coalesced, model: model)
    }

    func keyboardConnected(_ keyboard: GCKeyboard?, model: Model) {
        guard let keyboard = keyboard ?? GCKeyboard.coalesced else { return }
        if let previous = attachedKeyboard, previous !== keyboard {
            previous.keyboardInput?.keyChangedHandler = nil
        }
        attachedKeyboard = keyboard
        let deviceID = ObjectIdentifier(keyboard).hashValue
        keyboard.keyboardInput?.keyChangedHandler = { [weak self, weak model] _, _, keyCode, pressed in
            let handle = {
                guard let self, let model, model.canSendDesktopScancode, let worker = model.worker else { return }
                guard let scancode = ScancodeMap.mapExtendedPhysicalKey(keyCode.rawValue) else { return }
                if let event = self.heldScancodes.onKey(
                    deviceID: deviceID,
                    usage: keyCode.rawValue,
                    scancode: scancode,
                    pressed: pressed
                ) {
                    worker.sendKeyScancode(event.scancode, pressed: event.pressed)
                }
            }
            if Thread.isMainThread { handle() } else { DispatchQueue.main.async(execute: handle) }
        }
    }

    func keyboardDisconnected(_ keyboard: GCKeyboard?, model: Model) {
        guard let keyboard else { return }
        keyboard.keyboardInput?.keyChangedHandler = nil
        if attachedKeyboard === keyboard { attachedKeyboard = nil }
        let released = heldScancodes.disconnect(deviceID: ObjectIdentifier(keyboard).hashValue)
        if model.canSendDesktopScancode, let worker = model.worker {
            for scancode in released {
                worker.sendKeyScancode(scancode, pressed: false)
            }
        }
    }

    func detachKeyboard() {
        attachedKeyboard?.keyboardInput?.keyChangedHandler = nil
        attachedKeyboard = nil
        GCKeyboard.coalesced?.keyboardInput?.keyChangedHandler = nil
    }

    func neutralize(worker: Worker?, sendDesktopRelease: Bool, teardownHaptics: Bool) {
        rumbleEngine.stopAll(teardownEngines: teardownHaptics)
        let releasedScans = heldScancodes.releaseAll()
        let neutralPads = gamepadSlots.releaseAll()
        guard let worker else { return }
        if sendDesktopRelease {
            for scancode in releasedScans {
                worker.sendKeyScancode(scancode, pressed: false)
            }
        }
        for snapshot in neutralPads {
            worker.sendGamepad(snapshot)
        }
    }
}
