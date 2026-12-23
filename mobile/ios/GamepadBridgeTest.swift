import Foundation

@main enum GamepadBridgeTest {
    final class FakePad {
        var state = RawGamepadState()
    }

    static func main() {
        // 1. Button bitmasks match XInput wire format.
        let buttonCases: [(UInt16, UInt16)] = [
            (GamepadButton.dpadUp, 0x0001),
            (GamepadButton.dpadDown, 0x0002),
            (GamepadButton.dpadLeft, 0x0004),
            (GamepadButton.dpadRight, 0x0008),
            (GamepadButton.start, 0x0010),
            (GamepadButton.back, 0x0020),
            (GamepadButton.lThumb, 0x0040),
            (GamepadButton.rThumb, 0x0080),
            (GamepadButton.lb, 0x0100),
            (GamepadButton.rb, 0x0200),
            (GamepadButton.guide, 0x0400),
            (GamepadButton.a, 0x1000),
            (GamepadButton.b, 0x2000),
            (GamepadButton.x, 0x4000),
            (GamepadButton.y, 0x8000),
        ]
        for (actual, expected) in buttonCases {
            precondition(actual == expected)
        }

        // 2. Trigger & stick conversion with clamping and non-finite guards.
        precondition(RawGamepadState.toTrigger(.nan) == 0)
        precondition(RawGamepadState.toTrigger(.infinity) == 0)
        precondition(RawGamepadState.toTrigger(-1) == 0)
        precondition(RawGamepadState.toTrigger(0.5) == 128)
        precondition(RawGamepadState.toTrigger(1.5) == 255)

        precondition(RawGamepadState.toStick(.nan) == 0)
        precondition(RawGamepadState.toStick(-.infinity) == 0)
        precondition(RawGamepadState.toStick(-1) == -32768)
        precondition(RawGamepadState.toStick(1) == 32767)
        precondition(RawGamepadState.toStick(-5) == -32768)
        precondition(RawGamepadState.toStick(5) == 32767)
        precondition(RawGamepadState.toStick(0) == 0)

        // 3. Latch on attach blocks already-held buttons/triggers until released, while allowing fresh buttons immediately.
        var slots = GamepadSlots<FakePad>()
        let pad1 = FakePad()
        pad1.state = RawGamepadState(buttons: GamepadButton.a, leftTrigger: 0.8, rightTrigger: 0, leftX: -1, leftY: 1, rightX: 1, rightY: -1)
        let firstPoll = slots.syncPhysical([pad1]) { $0.state }
        precondition(slots.slot(of: pad1) == 0)
        precondition(slots.device(forSlot: 0) === pad1)
        precondition(firstPoll.detachedSlots.isEmpty)
        precondition(firstPoll.snapshots == [
            GamepadSnapshot(slot: 0, buttons: 0, lt: 0, rt: 0, lx: -32768, ly: 32767, rx: 32767, ry: -32768)
        ])

        // Newly pressed button B works immediately even while latched A stays blocked.
        pad1.state.buttons = GamepadButton.a | GamepadButton.b
        let secondPoll = slots.syncPhysical([pad1]) { $0.state }
        precondition(secondPoll.snapshots.first?.buttons == GamepadButton.b)
        precondition(secondPoll.snapshots.first?.lt == 0)

        // Releasing A and LT rearms them for subsequent presses.
        pad1.state = RawGamepadState()
        let neutralPoll = slots.syncPhysical([pad1]) { $0.state }
        precondition(neutralPoll.snapshots == [.neutral(slot: 0)])
        // Idle neutral is not spammed on repeat polls.
        precondition(slots.syncPhysical([pad1]) { $0.state }.snapshots.isEmpty)

        pad1.state = RawGamepadState(buttons: GamepadButton.a, leftTrigger: 1.0, rightTrigger: 0.5)
        let rearmed = slots.syncPhysical([pad1]) { $0.state }
        precondition(rearmed.snapshots == [
            GamepadSnapshot(slot: 0, buttons: GamepadButton.a, lt: 255, rt: 128, lx: 0, ly: 0, rx: 0, ry: 0)
        ])

        // 4. Stable slot order, 4-slot cap without eviction, and clean detach before reuse.
        let pad2 = FakePad(), pad3 = FakePad(), pad4 = FakePad(), pad5 = FakePad()
        _ = slots.syncPhysical([pad4, pad2, pad3, pad1, pad5]) { $0.state }
        precondition(slots.slot(of: pad1) == 0)
        precondition(slots.slot(of: pad4) == 1)
        precondition(slots.slot(of: pad2) == 2)
        precondition(slots.slot(of: pad3) == 3)
        precondition(slots.slot(of: pad5) == nil)
        // Virtual pad cannot evict when all 4 slots are occupied.
        precondition(slots.virtualButton(GamepadButton.x, down: true) == nil)

        // Replacing pad4 with pad5 unplugs slot 1 before reusing it.
        pad5.state = RawGamepadState(buttons: GamepadButton.start)
        let replaced = slots.syncPhysical([pad1, pad2, pad3, pad5]) { $0.state }
        precondition(replaced.detachedSlots == [1])
        precondition(replaced.snapshots.contains(.detached(slot: 1)))
        precondition(slots.slot(of: pad5) == 1)
        precondition(slots.device(forSlot: 1) === pad5)

        // Explicit disconnect unplugs and frees the slot.
        let disconnected = slots.disconnect(pad3)!
        precondition(disconnected.slot == 3 && disconnected.snapshot == .detached(slot: 3))
        precondition(!disconnected.snapshot.attached && GamepadSnapshot.neutral(slot: 3).attached)
        precondition(slots.disconnect(pad3) == nil)

        // 5. Virtual gamepad acquires free slot 3, combines buttons/triggers, and releases cleanly.
        let vDown = slots.virtualButton(GamepadButton.x, down: true)!
        precondition(vDown.slot == 3 && vDown.buttons == GamepadButton.x && vDown.lt == 0)
        precondition(slots.virtualSlot == 3 && slots.device(forSlot: 3) == nil)
        let vLT = slots.virtualTrigger(left: true, down: true)!
        precondition(vLT.slot == 3 && vLT.buttons == GamepadButton.x && vLT.lt == 255 && vLT.rt == 0)
        let vRT = slots.virtualTrigger(left: false, down: true)!
        precondition(vRT.rt == 255 && vRT.lt == 255)
        let vUp = slots.virtualButton(GamepadButton.x, down: false)!
        precondition(vUp.buttons == 0 && vUp.lt == 255 && vUp.rt == 255)

        let detached = slots.releaseAll()
        precondition(detached == [.detached(slot: 0), .detached(slot: 1), .detached(slot: 2), .detached(slot: 3)])
        precondition(slots.releaseAll().isEmpty)
        precondition(slots.virtualSlot == nil)
        precondition(slots.virtualButton(GamepadButton.a, down: false) == nil)

        // 6. Unchanged state is not resent, even while held; only changes go out.
        var focus = GamepadSlots<FakePad>()
        let held = FakePad()
        _ = focus.syncPhysical([held]) { $0.state }
        held.state = RawGamepadState(buttons: GamepadButton.a, leftTrigger: 1, leftX: 1)
        let pressed = focus.syncPhysical([held]) { $0.state }.snapshots
        precondition(pressed == [GamepadSnapshot(slot: 0, buttons: GamepadButton.a, lt: 255, rt: 0, lx: 32767, ly: 0, rx: 0, ry: 0)])
        precondition(focus.syncPhysical([held]) { $0.state }.snapshots.isEmpty)

        // forgetSent announces the same state again for a new session.
        focus.forgetSent()
        precondition(focus.syncPhysical([held]) { $0.state }.snapshots == pressed)

        // neutralizeAll keeps the slot and blocks what stays held until it is released.
        held.state.leftX = 0
        precondition(focus.attachVirtual() == .neutral(slot: 1))
        _ = focus.virtualButton(GamepadButton.b, down: true)
        _ = focus.virtualTrigger(left: false, down: true)
        precondition(focus.neutralizeAll() == [.neutral(slot: 0), .neutral(slot: 1)])
        precondition(focus.slot(of: held) == 0 && focus.virtualSlot == 1)
        precondition(focus.attachVirtual() == .neutral(slot: 1))
        precondition(focus.syncPhysical([held]) { $0.state }.snapshots.isEmpty)
        held.state.buttons = GamepadButton.a | GamepadButton.x
        let fresh = focus.syncPhysical([held]) { $0.state }.snapshots
        precondition(fresh.first?.buttons == GamepadButton.x && fresh.first?.lt == 0)
        held.state = RawGamepadState()
        precondition(focus.syncPhysical([held]) { $0.state }.snapshots == [.neutral(slot: 0)])
        held.state.buttons = GamepadButton.a
        precondition(focus.syncPhysical([held]) { $0.state }.snapshots.first?.buttons == GamepadButton.a)

        // 7. attachVirtual returns the current state; releaseVirtual unplugs.
        let current = focus.virtualButton(GamepadButton.y, down: true)!
        precondition(focus.attachVirtual() == current && current.buttons == GamepadButton.y)
        precondition(focus.releaseVirtual() == .detached(slot: 1))
        precondition(focus.releaseVirtual() == nil && focus.virtualSlot == nil)
        var full = GamepadSlots<FakePad>()
        _ = full.syncPhysical([FakePad(), FakePad(), FakePad(), FakePad()]) { $0.state }
        precondition(full.attachVirtual() == nil)

        // Axis movement is limited to one report every 4 ms; buttons and rest are not.
        var paced = GamepadSlots<FakePad>()
        let stick = FakePad()
        func poll(_ now: Double) -> (snapshots: [GamepadSnapshot], detachedSlots: [UInt8], flushAt: Double?) {
            paced.syncPhysical([stick], now: now) { $0.state }
        }
        _ = poll(1)
        stick.state.leftX = 0.5
        precondition(poll(1.01).snapshots.count == 1)
        stick.state.leftX = 0.6
        let early = poll(1.011)
        precondition(early.snapshots.isEmpty && early.flushAt == 1.01 + 0.004)
        stick.state.leftX = 1
        precondition(poll(1.012).snapshots.isEmpty)
        let flushed = poll(1.015)
        precondition(flushed.snapshots.first?.lx == 32767 && flushed.flushAt == nil)
        stick.state.buttons = GamepadButton.a
        precondition(poll(1.0151).snapshots.first?.buttons == GamepadButton.a)
        stick.state.leftX = 0
        precondition(poll(1.0152).snapshots.first?.lx == 0)

        // 8. Rumble binary event 25 parser: unsigned bytes, slot bounds, 500 ms cap, stop on (0,0).
        precondition(RumbleParser.parse(Data()) == nil)
        precondition(RumbleParser.parse(Data([0, 10])) == nil)
        precondition(RumbleParser.parse(Data([0, 10, 20, 30])) == nil)
        precondition(RumbleParser.parse(Data([4, 10, 20])) == nil)
        precondition(RumbleParser.parse(Data([255, 10, 20])) == nil)

        let stop = RumbleParser.parse(Data([2, 0, 0]))!
        precondition(stop.slot == 2 && stop.left == 0 && stop.right == 0 && stop.duration == 0)
        precondition(stop.intensity == 0 && stop.sharpness == 0)

        let strong = RumbleParser.parse(Data([3, 0x80, 0xFF]))!
        precondition(strong.slot == 3 && strong.left == 128 && strong.right == 255)
        precondition(strong.duration == 0.5)
        precondition(strong.intensity == 1.0)
        precondition(abs(strong.sharpness - (255.0 / 383.0)) < 0.001)

        let lowOnly = RumbleParser.parse(Data([0, 200, 0]))!
        precondition(lowOnly.slot == 0 && lowOnly.duration == 0.5)
        precondition(abs(lowOnly.intensity - (200.0 / 255.0)) < 0.001)
        precondition(lowOnly.sharpness == 0)

        print("OK gamepad slots, latch, virtual buttons/triggers, focus loss, disconnect and 500ms rumble parser")
    }
}
