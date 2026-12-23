import Foundation

// Pure-Swift Xbox 360 gamepad state, 4-slot allocator, focus latch, and rumble parser.
// Kept free of UIKit/GameController/CoreHaptics imports so swiftc can test it directly on macOS.

struct GamepadSnapshot: Equatable {
    let slot: UInt8
    let buttons: UInt16
    let lt: UInt8
    let rt: UInt8
    let lx: Int16
    let ly: Int16
    let rx: Int16
    let ry: Int16
    var attached = true

    static func neutral(slot: UInt8) -> GamepadSnapshot {
        GamepadSnapshot(slot: slot, buttons: 0, lt: 0, rt: 0, lx: 0, ly: 0, rx: 0, ry: 0)
    }

    static func detached(slot: UInt8) -> GamepadSnapshot {
        GamepadSnapshot(slot: slot, buttons: 0, lt: 0, rt: 0, lx: 0, ly: 0, rx: 0, ry: 0, attached: false)
    }

    // Buttons, attachment and a control back at rest cannot wait; other axis movement can.
    func onlyMoved(from old: GamepadSnapshot) -> Bool {
        attached == old.attached && buttons == old.buttons &&
            zip([lt, rt], [old.lt, old.rt]).allSatisfy { $0 != 0 || $1 == 0 } &&
            zip([lx, ly, rx, ry], [old.lx, old.ly, old.rx, old.ry]).allSatisfy { $0 != 0 || $1 == 0 }
    }
}

enum GamepadButton {
    static let dpadUp: UInt16 = 0x0001
    static let dpadDown: UInt16 = 0x0002
    static let dpadLeft: UInt16 = 0x0004
    static let dpadRight: UInt16 = 0x0008
    static let start: UInt16 = 0x0010
    static let back: UInt16 = 0x0020
    static let lThumb: UInt16 = 0x0040
    static let rThumb: UInt16 = 0x0080
    static let lb: UInt16 = 0x0100
    static let rb: UInt16 = 0x0200
    static let guide: UInt16 = 0x0400
    static let a: UInt16 = 0x1000
    static let b: UInt16 = 0x2000
    static let x: UInt16 = 0x4000
    static let y: UInt16 = 0x8000
}

struct RawGamepadState: Equatable {
    var buttons: UInt16 = 0
    var leftTrigger: Float = 0
    var rightTrigger: Float = 0
    var leftX: Float = 0
    var leftY: Float = 0
    var rightX: Float = 0
    var rightY: Float = 0

    static func toTrigger(_ value: Float) -> UInt8 {
        guard value.isFinite else { return 0 }
        let clamped = max(0, min(1, value))
        return UInt8(max(0, min(255, Int((clamped * 255).rounded()))))
    }

    // Apple GameController and XInput both use +1 = up, -1 = down on thumbstick Y axes.
    static func toStick(_ value: Float) -> Int16 {
        guard value.isFinite else { return 0 }
        let clamped = max(-1, min(1, value))
        let scaled = clamped < 0 ? clamped * 32768 : clamped * 32767
        return Int16(max(-32768, min(32767, Int(scaled.rounded()))))
    }
}

// On attach or resume, block only controls already held until each returns to neutral.
struct GamepadGate: Equatable {
    private var resume = false
    private var blocked: UInt32 = 0

    mutating func reset() {
        resume = true
    }

    mutating func filter(buttons: UInt16, lt: UInt8, rt: UInt8) -> (buttons: UInt16, lt: UInt8, rt: UInt8) {
        let held = UInt32(buttons) | (lt != 0 ? (1 << 16) : 0) | (rt != 0 ? (1 << 17) : 0)
        blocked = resume ? held : (blocked & held)
        resume = false
        let allowed = held & ~blocked
        return (
            UInt16(allowed & 0xFFFF),
            (allowed & (1 << 16)) != 0 ? lt : 0,
            (allowed & (1 << 17)) != 0 ? rt : 0
        )
    }
}

struct GamepadSlots<Device: AnyObject> {
    static var maxSlots: Int { 4 }
    static var axisInterval: Double { 0.004 }

    private struct PhysicalSlot {
        let device: Device
        var gate: GamepadGate
        var lastSent: GamepadSnapshot?
        var sentAt = -Double.infinity
    }

    private struct VirtualSlot {
        var buttons: UInt16 = 0
        var ltDown = false
        var rtDown = false

        func snapshot(slot: UInt8) -> GamepadSnapshot {
            GamepadSnapshot(
                slot: slot,
                buttons: buttons,
                lt: ltDown ? 255 : 0,
                rt: rtDown ? 255 : 0,
                lx: 0,
                ly: 0,
                rx: 0,
                ry: 0
            )
        }
    }

    private enum SlotEntry {
        case physical(PhysicalSlot)
        case virtual(VirtualSlot)
    }

    private var slots: [SlotEntry?] = Array(repeating: nil, count: 4)

    func slot(of device: Device) -> UInt8? {
        for (i, entry) in slots.enumerated() {
            if case .physical(let state) = entry, state.device === device {
                return UInt8(i)
            }
        }
        return nil
    }

    func device(forSlot slot: UInt8) -> Device? {
        let index = Int(slot)
        guard slots.indices.contains(index) else { return nil }
        if case .physical(let state) = slots[index] {
            return state.device
        }
        return nil
    }

    var virtualSlot: UInt8? {
        for (i, entry) in slots.enumerated() {
            if case .virtual = entry {
                return UInt8(i)
            }
        }
        return nil
    }

    private func firstFreeIndex() -> Int? {
        slots.firstIndex(where: { $0 == nil })
    }

    // Axis movement closer than axisInterval is held back: poll again at flushAt for the latest value.
    mutating func syncPhysical(_ available: [Device], now: Double = .infinity, read: (Device) -> RawGamepadState) -> (snapshots: [GamepadSnapshot], detachedSlots: [UInt8], flushAt: Double?) {
        var flushAt: Double?
        var snapshots: [GamepadSnapshot] = []
        var detachedSlots: [UInt8] = []

        // Detach disconnected devices before assigning vacated slots to newcomers.
        for i in slots.indices {
            if case .physical(let state) = slots[i], !available.contains(where: { $0 === state.device }) {
                let slot = UInt8(i)
                snapshots.append(.detached(slot: slot))
                detachedSlots.append(slot)
                slots[i] = nil
            }
        }

        // Attach newly discovered devices without evicting active slots.
        for candidate in available {
            guard slot(of: candidate) == nil, let free = firstFreeIndex() else { continue }
            var gate = GamepadGate()
            gate.reset()
            slots[free] = .physical(PhysicalSlot(device: candidate, gate: gate, lastSent: nil))
        }

        // Sample all active physical slots.
        for i in slots.indices {
            guard case .physical(var state) = slots[i] else { continue }
            let raw = read(state.device)
            let filtered = state.gate.filter(
                buttons: raw.buttons,
                lt: RawGamepadState.toTrigger(raw.leftTrigger),
                rt: RawGamepadState.toTrigger(raw.rightTrigger)
            )
            let snap = GamepadSnapshot(
                slot: UInt8(i),
                buttons: filtered.buttons,
                lt: filtered.lt,
                rt: filtered.rt,
                lx: RawGamepadState.toStick(raw.leftX),
                ly: RawGamepadState.toStick(raw.leftY),
                rx: RawGamepadState.toStick(raw.rightX),
                ry: RawGamepadState.toStick(raw.rightY)
            )
            if state.lastSent != snap {
                let due = state.sentAt + Self.axisInterval
                if let last = state.lastSent, now < due, snap.onlyMoved(from: last) {
                    flushAt = min(flushAt ?? due, due)
                } else {
                    snapshots.append(snap)
                    state.lastSent = snap
                    state.sentAt = now
                }
            }
            slots[i] = .physical(state)
        }

        return (snapshots, detachedSlots, flushAt)
    }

    mutating func disconnect(_ device: Device) -> (snapshot: GamepadSnapshot, slot: UInt8)? {
        guard let slot = slot(of: device) else { return nil }
        slots[Int(slot)] = nil
        return (.detached(slot: slot), slot)
    }

    mutating func virtualButton(_ bit: UInt16, down: Bool) -> GamepadSnapshot? {
        guard bit != 0 else { return nil }
        let index: Int
        if let existing = virtualSlot {
            index = Int(existing)
        } else if down, let free = firstFreeIndex() {
            slots[free] = .virtual(VirtualSlot())
            index = free
        } else {
            return nil
        }
        guard case .virtual(var state) = slots[index] else { return nil }
        if down { state.buttons |= bit } else { state.buttons &= ~bit }
        slots[index] = .virtual(state)
        return state.snapshot(slot: UInt8(index))
    }

    mutating func virtualTrigger(left: Bool, down: Bool) -> GamepadSnapshot? {
        let index: Int
        if let existing = virtualSlot {
            index = Int(existing)
        } else if down, let free = firstFreeIndex() {
            slots[free] = .virtual(VirtualSlot())
            index = free
        } else {
            return nil
        }
        guard case .virtual(var state) = slots[index] else { return nil }
        if left { state.ltDown = down } else { state.rtDown = down }
        slots[index] = .virtual(state)
        return state.snapshot(slot: UInt8(index))
    }

    // Claims a slot as soon as the on-screen pad is shown, before any press.
    mutating func attachVirtual() -> GamepadSnapshot? {
        if let slot = virtualSlot, case .virtual(let state) = slots[Int(slot)] {
            return state.snapshot(slot: slot)
        }
        guard let free = firstFreeIndex() else { return nil }
        slots[free] = .virtual(VirtualSlot())
        return .neutral(slot: UInt8(free))
    }

    mutating func releaseVirtual() -> GamepadSnapshot? {
        guard let slot = virtualSlot else { return nil }
        slots[Int(slot)] = nil
        return .detached(slot: slot)
    }

    // Session end only: every pad is unplugged from the host.
    mutating func releaseAll() -> [GamepadSnapshot] {
        var detached: [GamepadSnapshot] = []
        for i in slots.indices where slots[i] != nil {
            detached.append(.detached(slot: UInt8(i)))
            slots[i] = nil
        }
        return detached
    }

    // Focus loss: pads stay plugged in, and controls still held are blocked until released.
    mutating func neutralizeAll() -> [GamepadSnapshot] {
        var neutrals: [GamepadSnapshot] = []
        for i in slots.indices {
            let neutral = GamepadSnapshot.neutral(slot: UInt8(i))
            switch slots[i] {
            case .physical(var state):
                state.gate.reset()
                state.lastSent = neutral
                slots[i] = .physical(state)
            case .virtual:
                slots[i] = .virtual(VirtualSlot())
            case nil:
                continue
            }
            neutrals.append(neutral)
        }
        return neutrals
    }

    // A new session knows no pads, so unchanged state has to be announced again.
    mutating func forgetSent() {
        for i in slots.indices {
            guard case .physical(var state) = slots[i] else { continue }
            state.lastSent = nil
            slots[i] = .physical(state)
        }
    }
}

struct RumbleCommand: Equatable {
    let slot: UInt8
    let left: UInt8
    let right: UInt8
    let duration: Double

    var intensity: Float {
        Float(max(left, right)) / 255.0
    }

    var sharpness: Float {
        let total = Float(left) + Float(right)
        guard total > 0 else { return 0 }
        return Float(right) / total
    }
}

enum RumbleParser {
    static let maxDurationSeconds: Double = 0.5

    static func parse(_ data: Data) -> RumbleCommand? {
        guard data.count == 3 else { return nil }
        let start = data.startIndex
        let slot = data[start]
        guard slot < UInt8(GamepadSlots<AnyObject>.maxSlots) else { return nil }
        let left = data[data.index(start, offsetBy: 1)]
        let right = data[data.index(start, offsetBy: 2)]
        let duration = (left == 0 && right == 0) ? 0.0 : maxDurationSeconds
        return RumbleCommand(slot: slot, left: left, right: right, duration: duration)
    }
}
