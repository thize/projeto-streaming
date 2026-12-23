// Pure-Swift USB HID Keyboard Usage (GCKeyCode.rawValue) to PC Set 1 scancode mapping.
// Kept free of UIKit/GameController imports so swiftc can test it directly on macOS.

struct Scancode: Hashable {
    let scan: UInt16
    let extended: Bool

    init?(scan: UInt16, extended: Bool = false) {
        guard scan >= 1 && scan <= 0x7E else { return nil }
        self.scan = scan
        self.extended = extended
    }
}

enum ScancodeMap {
    // Seven legacy HeldKeys keys already translated to Set 1 scancodes by mobile/src/lib.rs in DTP1 mode:
    // W (0x1A), A (0x04), S (0x16), D (0x07), Space (0x2C), E (0x08), F (0x09).
    static let legacyHIDUsageIDs: Set<Int> = [0x1A, 0x04, 0x16, 0x07, 0x2C, 0x08, 0x09]

    static func mapHIDUsage(_ usage: Int) -> Scancode? {
        switch usage {
        // Letters A-Z (USB HID 0x04..0x1D)
        case 0x04: return Scancode(scan: 0x1E) // A
        case 0x05: return Scancode(scan: 0x30) // B
        case 0x06: return Scancode(scan: 0x2E) // C
        case 0x07: return Scancode(scan: 0x20) // D
        case 0x08: return Scancode(scan: 0x12) // E
        case 0x09: return Scancode(scan: 0x21) // F
        case 0x0A: return Scancode(scan: 0x22) // G
        case 0x0B: return Scancode(scan: 0x23) // H
        case 0x0C: return Scancode(scan: 0x17) // I
        case 0x0D: return Scancode(scan: 0x24) // J
        case 0x0E: return Scancode(scan: 0x25) // K
        case 0x0F: return Scancode(scan: 0x26) // L
        case 0x10: return Scancode(scan: 0x32) // M
        case 0x11: return Scancode(scan: 0x31) // N
        case 0x12: return Scancode(scan: 0x18) // O
        case 0x13: return Scancode(scan: 0x19) // P
        case 0x14: return Scancode(scan: 0x10) // Q
        case 0x15: return Scancode(scan: 0x13) // R
        case 0x16: return Scancode(scan: 0x1F) // S
        case 0x17: return Scancode(scan: 0x14) // T
        case 0x18: return Scancode(scan: 0x16) // U
        case 0x19: return Scancode(scan: 0x2F) // V
        case 0x1A: return Scancode(scan: 0x11) // W
        case 0x1B: return Scancode(scan: 0x2D) // X
        case 0x1C: return Scancode(scan: 0x15) // Y
        case 0x1D: return Scancode(scan: 0x2C) // Z

        // Digits 1-9, 0 (USB HID 0x1E..0x27)
        case 0x1E: return Scancode(scan: 0x02) // 1
        case 0x1F: return Scancode(scan: 0x03) // 2
        case 0x20: return Scancode(scan: 0x04) // 3
        case 0x21: return Scancode(scan: 0x05) // 4
        case 0x22: return Scancode(scan: 0x06) // 5
        case 0x23: return Scancode(scan: 0x07) // 6
        case 0x24: return Scancode(scan: 0x08) // 7
        case 0x25: return Scancode(scan: 0x09) // 8
        case 0x26: return Scancode(scan: 0x0A) // 9
        case 0x27: return Scancode(scan: 0x0B) // 0

        // Whitespace, punctuation & control
        case 0x28: return Scancode(scan: 0x1C) // Return/Enter
        case 0x29: return Scancode(scan: 0x01) // Escape
        case 0x2A: return Scancode(scan: 0x0E) // Backspace
        case 0x2B: return Scancode(scan: 0x0F) // Tab
        case 0x2C: return Scancode(scan: 0x39) // Spacebar
        case 0x2D: return Scancode(scan: 0x0C) // Hyphen/Minus
        case 0x2E: return Scancode(scan: 0x0D) // Equal
        case 0x2F: return Scancode(scan: 0x1A) // Open Bracket
        case 0x30: return Scancode(scan: 0x1B) // Close Bracket
        case 0x31: return Scancode(scan: 0x2B) // Backslash
        case 0x32: return Scancode(scan: 0x2B) // Non-US Pound (#/~)
        case 0x33: return Scancode(scan: 0x27) // Semicolon
        case 0x34: return Scancode(scan: 0x28) // Quote/Apostrophe
        case 0x35: return Scancode(scan: 0x29) // Grave Accent
        case 0x36: return Scancode(scan: 0x33) // Comma
        case 0x37: return Scancode(scan: 0x34) // Period
        case 0x38: return Scancode(scan: 0x35) // Slash
        case 0x39: return Scancode(scan: 0x3A) // Caps Lock

        // Function keys F1-F12 (USB HID 0x3A..0x45)
        case 0x3A: return Scancode(scan: 0x3B) // F1
        case 0x3B: return Scancode(scan: 0x3C) // F2
        case 0x3C: return Scancode(scan: 0x3D) // F3
        case 0x3D: return Scancode(scan: 0x3E) // F4
        case 0x3E: return Scancode(scan: 0x3F) // F5
        case 0x3F: return Scancode(scan: 0x40) // F6
        case 0x40: return Scancode(scan: 0x41) // F7
        case 0x41: return Scancode(scan: 0x42) // F8
        case 0x42: return Scancode(scan: 0x43) // F9
        case 0x43: return Scancode(scan: 0x44) // F10
        case 0x44: return Scancode(scan: 0x57) // F11
        case 0x45: return Scancode(scan: 0x58) // F12

        // System & navigation cluster
        case 0x46: return Scancode(scan: 0x37, extended: true) // Print Screen
        case 0x47: return Scancode(scan: 0x46)                 // Scroll Lock
        case 0x49: return Scancode(scan: 0x52, extended: true) // Insert
        case 0x4A: return Scancode(scan: 0x47, extended: true) // Home
        case 0x4B: return Scancode(scan: 0x49, extended: true) // Page Up
        case 0x4C: return Scancode(scan: 0x53, extended: true) // Delete Forward
        case 0x4D: return Scancode(scan: 0x4F, extended: true) // End
        case 0x4E: return Scancode(scan: 0x51, extended: true) // Page Down
        case 0x4F: return Scancode(scan: 0x4D, extended: true) // Right Arrow
        case 0x50: return Scancode(scan: 0x4B, extended: true) // Left Arrow
        case 0x51: return Scancode(scan: 0x50, extended: true) // Down Arrow
        case 0x52: return Scancode(scan: 0x48, extended: true) // Up Arrow

        // Keypad
        case 0x53: return Scancode(scan: 0x45)                 // Keypad Num Lock
        case 0x54: return Scancode(scan: 0x35, extended: true) // Keypad /
        case 0x55: return Scancode(scan: 0x37)                 // Keypad *
        case 0x56: return Scancode(scan: 0x4A)                 // Keypad -
        case 0x57: return Scancode(scan: 0x4E)                 // Keypad +
        case 0x58: return Scancode(scan: 0x1C, extended: true) // Keypad Enter
        case 0x59: return Scancode(scan: 0x4F)                 // Keypad 1
        case 0x5A: return Scancode(scan: 0x50)                 // Keypad 2
        case 0x5B: return Scancode(scan: 0x51)                 // Keypad 3
        case 0x5C: return Scancode(scan: 0x4B)                 // Keypad 4
        case 0x5D: return Scancode(scan: 0x4C)                 // Keypad 5
        case 0x5E: return Scancode(scan: 0x4D)                 // Keypad 6
        case 0x5F: return Scancode(scan: 0x47)                 // Keypad 7
        case 0x60: return Scancode(scan: 0x48)                 // Keypad 8
        case 0x61: return Scancode(scan: 0x49)                 // Keypad 9
        case 0x62: return Scancode(scan: 0x52)                 // Keypad 0
        case 0x63: return Scancode(scan: 0x53)                 // Keypad .
        case 0x64: return Scancode(scan: 0x56)                 // ISO Non-US Backslash
        case 0x65: return Scancode(scan: 0x5D, extended: true) // Application/Menu
        case 0x85: return Scancode(scan: 0x7E)                 // Keypad Comma (ABNT2 keypad dot)
        case 0x87: return Scancode(scan: 0x73)                 // International1 (ABNT2 slash)

        // Modifiers (USB HID 0xE0..0xE7)
        case 0xE0: return Scancode(scan: 0x1D)                 // Left Control
        case 0xE1: return Scancode(scan: 0x2A)                 // Left Shift
        case 0xE2: return Scancode(scan: 0x38)                 // Left Alt/Option
        case 0xE3: return Scancode(scan: 0x5B, extended: true) // Left GUI/Command
        case 0xE4: return Scancode(scan: 0x1D, extended: true) // Right Control
        case 0xE5: return Scancode(scan: 0x36)                 // Right Shift
        case 0xE6: return Scancode(scan: 0x38, extended: true) // Right Alt/Option
        case 0xE7: return Scancode(scan: 0x5C, extended: true) // Right GUI/Command
        default: return nil
        }
    }

    // Returns nil for the 7 legacy HeldKeys keys so desktop input never double-sends them.
    static func mapExtendedPhysicalKey(_ usage: Int) -> Scancode? {
        guard !legacyHIDUsageIDs.contains(usage) else { return nil }
        return mapHIDUsage(usage)
    }
}

// Tracks physical (deviceID, usage) presses with per-scancode ref-counting and repeat suppression.
struct HeldScancodes {
    private struct KeySource: Hashable {
        let deviceID: Int
        let usage: Int
    }

    private var pressed: [KeySource: Scancode] = [:]
    private var counts: [Scancode: Int] = [:]

    var activeCount: Int { counts.count }

    mutating func onKey(deviceID: Int, usage: Int, scancode: Scancode, pressed down: Bool) -> (scancode: Scancode, pressed: Bool)? {
        let source = KeySource(deviceID: deviceID, usage: usage)
        if down {
            guard pressed[source] == nil else { return nil }
            pressed[source] = scancode
            let previous = counts[scancode] ?? 0
            counts[scancode] = previous + 1
            return previous == 0 ? (scancode, true) : nil
        }
        guard let existing = pressed.removeValue(forKey: source) else { return nil }
        let remaining = (counts[existing] ?? 1) - 1
        if remaining <= 0 {
            counts.removeValue(forKey: existing)
            return (existing, false)
        }
        counts[existing] = remaining
        return nil
    }

    mutating func disconnect(deviceID: Int) -> [Scancode] {
        var released: [Scancode] = []
        for (source, scancode) in pressed where source.deviceID == deviceID {
            pressed.removeValue(forKey: source)
            let remaining = (counts[scancode] ?? 1) - 1
            if remaining <= 0 {
                counts.removeValue(forKey: scancode)
                released.append(scancode)
            } else {
                counts[scancode] = remaining
            }
        }
        return released
    }

    mutating func releaseAll() -> [Scancode] {
        let released = Array(counts.keys)
        pressed.removeAll()
        counts.removeAll()
        return released
    }
}
