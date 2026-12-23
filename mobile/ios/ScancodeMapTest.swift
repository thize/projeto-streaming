import GameController

@main enum ScancodeMapTest {
    static func main() {
        // 1. Seven legacy HeldKeys keys stay excluded from extended physical scancodes (no DTP1 duplicates).
        let legacy: [(GCKeyCode, UInt16)] = [
            (.keyW, 0x11),
            (.keyA, 0x1E),
            (.keyS, 0x1F),
            (.keyD, 0x20),
            (.spacebar, 0x39),
            (.keyE, 0x12),
            (.keyF, 0x21),
        ]
        for (code, rawScan) in legacy {
            precondition(ScancodeMap.mapHIDUsage(code.rawValue) == Scancode(scan: rawScan, extended: false))
            precondition(ScancodeMap.mapExtendedPhysicalKey(code.rawValue) == nil)
        }

        // 2. Navigation, modifiers, function, punctuation, and system keys match GCKeyCode HID values.
        let extendedCases: [(GCKeyCode, UInt16, Bool)] = [
            (.upArrow, 0x48, true),
            (.downArrow, 0x50, true),
            (.leftArrow, 0x4B, true),
            (.rightArrow, 0x4D, true),
            (.pageUp, 0x49, true),
            (.pageDown, 0x51, true),
            (.deleteForward, 0x53, true),
            (.home, 0x47, true),
            (.end, 0x4F, true),
            (.insert, 0x52, true),
            (.printScreen, 0x37, true),
            (.application, 0x5D, true),
            (.leftShift, 0x2A, false),
            (.rightShift, 0x36, false),
            (.leftControl, 0x1D, false),
            (.rightControl, 0x1D, true),
            (.leftAlt, 0x38, false),
            (.rightAlt, 0x38, true),
            (.leftGUI, 0x5B, true),
            (.rightGUI, 0x5C, true),
            (.returnOrEnter, 0x1C, false),
            (.escape, 0x01, false),
            (.deleteOrBackspace, 0x0E, false),
            (.tab, 0x0F, false),
            (.capsLock, 0x3A, false),
            (.F1, 0x3B, false),
            (.F10, 0x44, false),
            (.F11, 0x57, false),
            (.F12, 0x58, false),
            (.one, 0x02, false),
            (.zero, 0x0B, false),
            (.keyQ, 0x10, false),
            (.keyZ, 0x2C, false),
            (.nonUSBackslash, 0x56, false),
            (.keypadEnter, 0x1C, true),
            (.international1, 0x73, false),
            (GCKeyCode(rawValue: 0x85), 0x7E, false), // Keypad Comma has no named constant.
        ]
        for (code, scan, extended) in extendedCases {
            precondition(ScancodeMap.mapExtendedPhysicalKey(code.rawValue) == Scancode(scan: scan, extended: extended))
        }
        precondition(ScancodeMap.mapExtendedPhysicalKey(0) == nil)
        precondition(ScancodeMap.mapExtendedPhysicalKey(0xFFF) == nil)

        // 3. Protocol scancode range 1..=0x7E enforced.
        precondition(Scancode(scan: 0) == nil)
        precondition(Scancode(scan: 0x7F) == nil)
        precondition(Scancode(scan: 0x80) == nil)
        precondition(Scancode(scan: 1) != nil)
        precondition(Scancode(scan: 0x70) != nil)
        precondition(Scancode(scan: 0x73) != nil)
        precondition(Scancode(scan: 0x7E) != nil)

        // 4. HeldScancodes suppresses repeats, ref-counts aliases across devices, and releases cleanly.
        var held = HeldScancodes()
        let enter = Scancode(scan: 0x1C)!
        let esc = Scancode(scan: 0x01)!

        let first = held.onKey(deviceID: 1, usage: GCKeyCode.returnOrEnter.rawValue, scancode: enter, pressed: true)
        precondition(first?.scancode == enter && first?.pressed == true)
        precondition(held.onKey(deviceID: 1, usage: GCKeyCode.returnOrEnter.rawValue, scancode: enter, pressed: true) == nil)
        precondition(held.onKey(deviceID: 2, usage: GCKeyCode.returnOrEnter.rawValue, scancode: enter, pressed: true) == nil)
        precondition(held.activeCount == 1)

        precondition(held.onKey(deviceID: 1, usage: GCKeyCode.returnOrEnter.rawValue, scancode: enter, pressed: false) == nil)
        precondition(held.activeCount == 1)
        let lastUp = held.onKey(deviceID: 2, usage: GCKeyCode.returnOrEnter.rawValue, scancode: enter, pressed: false)
        precondition(lastUp?.scancode == enter && lastUp?.pressed == false)
        precondition(held.activeCount == 0)
        precondition(held.onKey(deviceID: 2, usage: GCKeyCode.returnOrEnter.rawValue, scancode: enter, pressed: false) == nil)

        _ = held.onKey(deviceID: 1, usage: GCKeyCode.returnOrEnter.rawValue, scancode: enter, pressed: true)
        _ = held.onKey(deviceID: 1, usage: GCKeyCode.escape.rawValue, scancode: esc, pressed: true)
        _ = held.onKey(deviceID: 2, usage: GCKeyCode.escape.rawValue, scancode: esc, pressed: true)
        precondition(held.disconnect(deviceID: 1) == [enter])
        precondition(held.activeCount == 1)
        precondition(held.releaseAll() == [esc])
        precondition(held.activeCount == 0)
        precondition(held.releaseAll().isEmpty)

        print("OK HID-to-Set1 scancodes, 7 legacy exclusions, range bounds and ref-counted release")
    }
}
