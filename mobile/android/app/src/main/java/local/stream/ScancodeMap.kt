package local.stream

/** Pure-JVM Android KeyEvent.KEYCODE_* to PC Set 1 scancode mapping (zero Android imports). */
internal data class Scancode(val scan: Int, val extended: Boolean = false) {
    init {
        require(scan in 1..0x7E) { "scancode out of range: $scan" }
    }
}

internal object ScancodeMap {
    // Legacy HeldKeys keys already emitted by mobile/src/lib.rs in DTP1 mode:
    // W, A, S, D, SPACE, E, F
    private val LEGACY_HELD_KEYS = setOf(
        51, // KEYCODE_W
        29, // KEYCODE_A
        47, // KEYCODE_S
        32, // KEYCODE_D
        62, // KEYCODE_SPACE
        33, // KEYCODE_E
        34, // KEYCODE_F
    )

    fun mapKeyCode(keyCode: Int): Scancode? = when (keyCode) {
        // Digits 0-9
        7 -> Scancode(0x0B)
        8 -> Scancode(0x02)
        9 -> Scancode(0x03)
        10 -> Scancode(0x04)
        11 -> Scancode(0x05)
        12 -> Scancode(0x06)
        13 -> Scancode(0x07)
        14 -> Scancode(0x08)
        15 -> Scancode(0x09)
        16 -> Scancode(0x0A)

        // Extended arrows
        19 -> Scancode(0x48, extended = true) // DPAD_UP
        20 -> Scancode(0x50, extended = true) // DPAD_DOWN
        21 -> Scancode(0x4B, extended = true) // DPAD_LEFT
        22 -> Scancode(0x4D, extended = true) // DPAD_RIGHT

        // Letters A-Z
        29 -> Scancode(0x1E) // A
        30 -> Scancode(0x30) // B
        31 -> Scancode(0x2E) // C
        32 -> Scancode(0x20) // D
        33 -> Scancode(0x12) // E
        34 -> Scancode(0x21) // F
        35 -> Scancode(0x22) // G
        36 -> Scancode(0x23) // H
        37 -> Scancode(0x17) // I
        38 -> Scancode(0x24) // J
        39 -> Scancode(0x25) // K
        40 -> Scancode(0x26) // L
        41 -> Scancode(0x32) // M
        42 -> Scancode(0x31) // N
        43 -> Scancode(0x18) // O
        44 -> Scancode(0x19) // P
        45 -> Scancode(0x10) // Q
        46 -> Scancode(0x13) // R
        47 -> Scancode(0x1F) // S
        48 -> Scancode(0x14) // T
        49 -> Scancode(0x16) // U
        50 -> Scancode(0x2F) // V
        51 -> Scancode(0x11) // W
        52 -> Scancode(0x2D) // X
        53 -> Scancode(0x15) // Y
        54 -> Scancode(0x2C) // Z

        // Punctuation & whitespace
        55 -> Scancode(0x33) // COMMA
        56 -> Scancode(0x34) // PERIOD
        61 -> Scancode(0x0F) // TAB
        62 -> Scancode(0x39) // SPACE
        66 -> Scancode(0x1C) // ENTER
        67 -> Scancode(0x0E) // DEL (Backspace)
        68 -> Scancode(0x29) // GRAVE
        69 -> Scancode(0x0C) // MINUS
        70 -> Scancode(0x0D) // EQUALS
        71 -> Scancode(0x1A) // LEFT_BRACKET
        72 -> Scancode(0x1B) // RIGHT_BRACKET
        73 -> Scancode(0x2B) // BACKSLASH
        74 -> Scancode(0x27) // SEMICOLON
        75 -> Scancode(0x28) // APOSTROPHE
        76 -> Scancode(0x35) // SLASH

        // Modifiers
        57 -> Scancode(0x38) // ALT_LEFT
        58 -> Scancode(0x38, extended = true) // ALT_RIGHT
        59 -> Scancode(0x2A) // SHIFT_LEFT
        60 -> Scancode(0x36) // SHIFT_RIGHT
        113 -> Scancode(0x1D) // CTRL_LEFT
        114 -> Scancode(0x1D, extended = true) // CTRL_RIGHT
        117 -> Scancode(0x5B, extended = true) // META_LEFT
        118 -> Scancode(0x5C, extended = true) // META_RIGHT

        // System / navigation
        92 -> Scancode(0x49, extended = true) // PAGE_UP
        93 -> Scancode(0x51, extended = true) // PAGE_DOWN
        111 -> Scancode(0x01) // ESCAPE
        112 -> Scancode(0x53, extended = true) // FORWARD_DEL (Delete)
        115 -> Scancode(0x3A) // CAPS_LOCK
        122 -> Scancode(0x47, extended = true) // MOVE_HOME
        123 -> Scancode(0x4F, extended = true) // MOVE_END
        124 -> Scancode(0x52, extended = true) // INSERT

        // Function keys F1-F12
        131 -> Scancode(0x3B) // F1
        132 -> Scancode(0x3C) // F2
        133 -> Scancode(0x3D) // F3
        134 -> Scancode(0x3E) // F4
        135 -> Scancode(0x3F) // F5
        136 -> Scancode(0x40) // F6
        137 -> Scancode(0x41) // F7
        138 -> Scancode(0x42) // F8
        139 -> Scancode(0x43) // F9
        140 -> Scancode(0x44) // F10
        141 -> Scancode(0x57) // F11
        142 -> Scancode(0x58) // F12
        217 -> Scancode(0x73) // RO (ABNT2 slash)
        159 -> Scancode(0x7E) // NUMPAD_COMMA (ABNT2 keypad dot)
        else -> null
    }

    /** Returns null for the 7 legacy HeldKeys keys so desktop input never double-sends them. */
    fun mapExtendedPhysicalKey(keyCode: Int): Scancode? {
        if (keyCode in LEGACY_HELD_KEYS) return null
        return mapKeyCode(keyCode)
    }
}

/** Tracks physical (deviceId, keyCode) presses with per-scancode ref-counting. */
internal class HeldScancodes {
    private val pressed = mutableMapOf<Pair<Int, Int>, Scancode>()
    private val counts = mutableMapOf<Scancode, Int>()

    val activeCount: Int get() = counts.size

    fun onKey(deviceId: Int, keyCode: Int, scancode: Scancode, down: Boolean): Pair<Scancode, Boolean>? {
        val source = deviceId to keyCode
        if (down) {
            if (source in pressed) return null
            pressed[source] = scancode
            val previous = counts[scancode] ?: 0
            counts[scancode] = previous + 1
            return if (previous == 0) scancode to true else null
        }
        val existing = pressed.remove(source) ?: return null
        val remaining = (counts[existing] ?: 1) - 1
        return if (remaining <= 0) {
            counts.remove(existing)
            existing to false
        } else {
            counts[existing] = remaining
            null
        }
    }

    fun disconnect(deviceId: Int): List<Scancode> {
        val released = mutableListOf<Scancode>()
        val iterator = pressed.entries.iterator()
        while (iterator.hasNext()) {
            val entry = iterator.next()
            if (entry.key.first != deviceId) continue
            iterator.remove()
            val scancode = entry.value
            val remaining = (counts[scancode] ?: 1) - 1
            if (remaining <= 0) {
                counts.remove(scancode)
                released.add(scancode)
            } else {
                counts[scancode] = remaining
            }
        }
        return released
    }

    fun releaseAll(): List<Scancode> {
        val released = counts.keys.toList()
        pressed.clear()
        counts.clear()
        return released
    }
}
