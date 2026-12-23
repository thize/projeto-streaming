package local.stream

import org.junit.Assert.*
import org.junit.Test

class ScancodeMapTest {
    @Test fun excludesSevenLegacyHeldKeysFromExtendedPhysicalMap() {
        val legacy = listOf(
            51 to 0x11, // W
            29 to 0x1E, // A
            47 to 0x1F, // S
            32 to 0x20, // D
            62 to 0x39, // SPACE
            33 to 0x12, // E
            34 to 0x21, // F
        )
        for ((keyCode, rawScan) in legacy) {
            assertEquals(Scancode(rawScan, false), ScancodeMap.mapKeyCode(keyCode))
            assertNull("Legacy HeldKeys key $keyCode must stay null", ScancodeMap.mapExtendedPhysicalKey(keyCode))
        }
    }

    @Test fun mapsExtendedNavigationModifiersAndFunctionKeys() {
        assertEquals(Scancode(0x48, true), ScancodeMap.mapExtendedPhysicalKey(19))  // DPAD_UP
        assertEquals(Scancode(0x50, true), ScancodeMap.mapExtendedPhysicalKey(20))  // DPAD_DOWN
        assertEquals(Scancode(0x4B, true), ScancodeMap.mapExtendedPhysicalKey(21))  // DPAD_LEFT
        assertEquals(Scancode(0x4D, true), ScancodeMap.mapExtendedPhysicalKey(22))  // DPAD_RIGHT
        assertEquals(Scancode(0x49, true), ScancodeMap.mapExtendedPhysicalKey(92))  // PAGE_UP
        assertEquals(Scancode(0x51, true), ScancodeMap.mapExtendedPhysicalKey(93))  // PAGE_DOWN
        assertEquals(Scancode(0x53, true), ScancodeMap.mapExtendedPhysicalKey(112)) // DELETE
        assertEquals(Scancode(0x47, true), ScancodeMap.mapExtendedPhysicalKey(122)) // HOME
        assertEquals(Scancode(0x4F, true), ScancodeMap.mapExtendedPhysicalKey(123)) // END
        assertEquals(Scancode(0x52, true), ScancodeMap.mapExtendedPhysicalKey(124)) // INSERT

        assertEquals(Scancode(0x2A, false), ScancodeMap.mapExtendedPhysicalKey(59))  // SHIFT_LEFT
        assertEquals(Scancode(0x36, false), ScancodeMap.mapExtendedPhysicalKey(60))  // SHIFT_RIGHT
        assertEquals(Scancode(0x1D, false), ScancodeMap.mapExtendedPhysicalKey(113)) // CTRL_LEFT
        assertEquals(Scancode(0x1D, true), ScancodeMap.mapExtendedPhysicalKey(114))  // CTRL_RIGHT
        assertEquals(Scancode(0x38, false), ScancodeMap.mapExtendedPhysicalKey(57))  // ALT_LEFT
        assertEquals(Scancode(0x38, true), ScancodeMap.mapExtendedPhysicalKey(58))   // ALT_RIGHT
        assertEquals(Scancode(0x5B, true), ScancodeMap.mapExtendedPhysicalKey(117))  // META_LEFT
        assertEquals(Scancode(0x5C, true), ScancodeMap.mapExtendedPhysicalKey(118))  // META_RIGHT

        assertEquals(Scancode(0x1C, false), ScancodeMap.mapExtendedPhysicalKey(66))  // ENTER
        assertEquals(Scancode(0x01, false), ScancodeMap.mapExtendedPhysicalKey(111)) // ESCAPE
        assertEquals(Scancode(0x0E, false), ScancodeMap.mapExtendedPhysicalKey(67))  // BACKSPACE
        assertEquals(Scancode(0x0F, false), ScancodeMap.mapExtendedPhysicalKey(61))  // TAB
        assertEquals(Scancode(0x3A, false), ScancodeMap.mapExtendedPhysicalKey(115)) // CAPS_LOCK
        assertEquals(Scancode(0x3B, false), ScancodeMap.mapExtendedPhysicalKey(131)) // F1
        assertEquals(Scancode(0x57, false), ScancodeMap.mapExtendedPhysicalKey(141)) // F11
        assertEquals(Scancode(0x58, false), ScancodeMap.mapExtendedPhysicalKey(142)) // F12
        assertEquals(Scancode(0x73, false), ScancodeMap.mapExtendedPhysicalKey(217)) // RO (ABNT2)
        assertEquals(Scancode(0x7E, false), ScancodeMap.mapExtendedPhysicalKey(159)) // NUMPAD_COMMA (ABNT2)
        assertNull(ScancodeMap.mapExtendedPhysicalKey(999))
    }

    @Test(expected = IllegalArgumentException::class)
    fun scancodeRejectsZero() {
        Scancode(0, false)
    }

    @Test(expected = IllegalArgumentException::class)
    fun scancodeRejectsAboveProtocolBound() {
        Scancode(0x7F, false)
    }

    @Test fun heldScancodesSuppressRepeatsRefCountAliasesAndRelease() {
        val held = HeldScancodes()
        val enter = Scancode(0x1C, false)
        val esc = Scancode(0x01, false)

        assertEquals(enter to true, held.onKey(1, 66, enter, true))
        assertNull(held.onKey(1, 66, enter, true)) // repeat suppressed
        assertNull(held.onKey(2, 66, enter, true)) // second device shares scancode
        assertEquals(1, held.activeCount)

        assertNull(held.onKey(1, 66, enter, false)) // device 2 still holds it
        assertEquals(1, held.activeCount)
        assertEquals(enter to false, held.onKey(2, 66, enter, false))
        assertEquals(0, held.activeCount)
        assertNull(held.onKey(2, 66, enter, false))

        assertEquals(enter to true, held.onKey(1, 66, enter, true))
        assertEquals(esc to true, held.onKey(1, 111, esc, true))
        assertNull(held.onKey(2, 111, esc, true))
        assertEquals(listOf(enter), held.disconnect(1)) // esc stays held by device 2
        assertEquals(1, held.activeCount)
        assertEquals(listOf(esc), held.releaseAll())
        assertEquals(0, held.activeCount)
        assertTrue(held.releaseAll().isEmpty())
    }
}
