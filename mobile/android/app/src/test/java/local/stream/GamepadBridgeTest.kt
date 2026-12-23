package local.stream

import org.junit.Assert.*
import org.junit.Test

class GamepadBridgeTest {
    @Test fun buttonMappingsMatchXInputBitmasks() {
        val slots = GamepadSlots()
        val cases = listOf(
            GamepadBridge.KEYCODE_BUTTON_A to GamepadBridge.A,
            GamepadBridge.KEYCODE_BUTTON_B to GamepadBridge.B,
            GamepadBridge.KEYCODE_BUTTON_X to GamepadBridge.X,
            GamepadBridge.KEYCODE_BUTTON_Y to GamepadBridge.Y,
            GamepadBridge.KEYCODE_BUTTON_L1 to GamepadBridge.LB,
            GamepadBridge.KEYCODE_BUTTON_R1 to GamepadBridge.RB,
            GamepadBridge.KEYCODE_BUTTON_THUMBL to GamepadBridge.LTHUMB,
            GamepadBridge.KEYCODE_BUTTON_THUMBR to GamepadBridge.RTHUMB,
            GamepadBridge.KEYCODE_BUTTON_START to GamepadBridge.START,
            GamepadBridge.KEYCODE_BUTTON_SELECT to GamepadBridge.BACK,
            GamepadBridge.KEYCODE_BUTTON_MODE to GamepadBridge.GUIDE,
            GamepadBridge.KEYCODE_DPAD_UP to GamepadBridge.DPAD_UP,
            GamepadBridge.KEYCODE_DPAD_DOWN to GamepadBridge.DPAD_DOWN,
            GamepadBridge.KEYCODE_DPAD_LEFT to GamepadBridge.DPAD_LEFT,
            GamepadBridge.KEYCODE_DPAD_RIGHT to GamepadBridge.DPAD_RIGHT,
        )
        for ((keyCode, expectedBit) in cases) {
            val down = slots.onKey(10, keyCode, true)!!
            assertEquals(0, down.slot)
            assertEquals(expectedBit, down.buttons)
            val up = slots.onKey(10, keyCode, false)!!
            assertEquals(0, up.buttons)
        }
        assertNull(slots.onKey(10, 999, true))
        assertNull(slots.onKey(77, GamepadBridge.KEYCODE_BUTTON_A, false))
    }

    @Test fun dpadButtonsAndHatMergeIndependently() {
        val slots = GamepadSlots()
        slots.onKey(1, GamepadBridge.KEYCODE_DPAD_UP, true)
        val merged = slots.onMotion(1, 0f, 0f, 0f, 0f, hatX = 1f, hatY = 0f, lTrigger = 0f, rTrigger = 0f)!!
        assertEquals(GamepadBridge.DPAD_UP or GamepadBridge.DPAD_RIGHT, merged.buttons)
        val hatReleased = slots.onMotion(1, 0f, 0f, 0f, 0f, hatX = 0f, hatY = 0f, lTrigger = 0f, rTrigger = 0f)!!
        assertEquals(GamepadBridge.DPAD_UP, hatReleased.buttons)
        val hatDownLeft = slots.onMotion(1, 0f, 0f, 0f, 0f, hatX = -0.8f, hatY = 0.8f, lTrigger = 0f, rTrigger = 0f)!!
        assertEquals(GamepadBridge.DPAD_UP or GamepadBridge.DPAD_LEFT or GamepadBridge.DPAD_DOWN, hatDownLeft.buttons)
        val dpadReleased = slots.onKey(1, GamepadBridge.KEYCODE_DPAD_UP, false)!!
        assertEquals(GamepadBridge.DPAD_LEFT or GamepadBridge.DPAD_DOWN, dpadReleased.buttons)
    }

    @Test fun stickYAxesAreInvertedAndValuesClampWithNaNAsZero() {
        val slots = GamepadSlots()
        val full = slots.onMotion(
            deviceId = 5,
            lx = -1f,
            ly = -1f,
            rx = 1f,
            ry = 1f,
            hatX = 0f,
            hatY = 0f,
            lTrigger = 0.2f,
            rTrigger = 0.4f,
            brake = 0.5f,
            gas = 1.5f
        )!!
        assertEquals(-32768, full.lx)
        assertEquals(32767, full.ly)
        assertEquals(32767, full.rx)
        assertEquals(-32768, full.ry)
        assertEquals(128, full.lt)
        assertEquals(255, full.rt)

        val nanAndOutOfBounds = slots.onMotion(
            deviceId = 5,
            lx = Float.NaN,
            ly = Float.NaN,
            rx = -5f,
            ry = -5f,
            hatX = Float.NaN,
            hatY = Float.NaN,
            lTrigger = Float.NaN,
            rTrigger = -2f,
            brake = Float.NaN,
            gas = Float.NaN
        )!!
        assertEquals(0, nanAndOutOfBounds.lx)
        assertEquals(0, nanAndOutOfBounds.ly)
        assertEquals(-32768, nanAndOutOfBounds.rx)
        assertEquals(32767, nanAndOutOfBounds.ry)
        assertEquals(0, nanAndOutOfBounds.lt)
        assertEquals(0, nanAndOutOfBounds.rt)
        assertEquals(0, nanAndOutOfBounds.buttons)
    }

    @Test fun digitalTriggersOverrideAnalogAndRestoreOnRelease() {
        val slots = GamepadSlots()
        slots.onMotion(2, 0f, 0f, 0f, 0f, 0f, 0f, lTrigger = 0.2f, rTrigger = 0.6f)
        val pressed = slots.onKey(2, GamepadBridge.KEYCODE_BUTTON_L2, true)!!
        assertEquals(255, pressed.lt)
        assertEquals(153, pressed.rt)
        val pressedR = slots.onKey(2, GamepadBridge.KEYCODE_BUTTON_R2, true)!!
        assertEquals(255, pressedR.lt)
        assertEquals(255, pressedR.rt)
        val releasedL = slots.onKey(2, GamepadBridge.KEYCODE_BUTTON_L2, false)!!
        assertEquals(51, releasedL.lt)
        assertEquals(255, releasedL.rt)
    }

    @Test fun slotLimitRejectsFifthWithoutEvictingActiveSlots() {
        val slots = GamepadSlots()
        assertEquals(0, slots.onKey(101, GamepadBridge.KEYCODE_BUTTON_A, true)!!.slot)
        assertEquals(1, slots.onKey(102, GamepadBridge.KEYCODE_BUTTON_B, true)!!.slot)
        assertEquals(2, slots.onKey(103, GamepadBridge.KEYCODE_BUTTON_X, true)!!.slot)
        assertEquals(3, slots.onKey(104, GamepadBridge.KEYCODE_BUTTON_Y, true)!!.slot)

        assertNull(slots.onKey(105, GamepadBridge.KEYCODE_BUTTON_A, true))
        assertNull(slots.onMotion(105, 1f, 0f, 0f, 0f, 0f, 0f, 0f, 0f))
        assertNull(slots.slotOf(105))
        assertEquals(0, slots.slotOf(101))
        assertEquals(3, slots.slotOf(104))

        val neutral = slots.disconnect(102)!!
        assertFalse(neutral.attached)
        assertEquals(GamepadSnapshot.detached(1), neutral)
        assertNull(slots.slotOf(102))
        assertNull(slots.disconnect(102))

        val reused = slots.onKey(105, GamepadBridge.KEYCODE_BUTTON_START, true)!!
        assertEquals(1, reused.slot)
        assertEquals(105, slots.deviceIdForSlot(1))
    }

    @Test fun virtualPadAndReleaseAllDetachActiveSlots() {
        val slots = GamepadSlots()
        slots.onKey(20, GamepadBridge.KEYCODE_BUTTON_A, true)
        val vDown = slots.virtualButton(GamepadBridge.X, true)!!
        assertEquals(1, vDown.slot)
        assertEquals(GamepadBridge.VIRTUAL_DEVICE_ID, slots.deviceIdForSlot(1))
        assertEquals(GamepadBridge.X, vDown.buttons)

        val vTrigger = slots.virtualTrigger(left = true, down = true)!!
        assertEquals(255, vTrigger.lt)
        assertEquals(GamepadBridge.X, vTrigger.buttons)

        val vUp = slots.virtualButton(GamepadBridge.X, false)!!
        assertEquals(0, vUp.buttons)
        assertEquals(255, vUp.lt)

        val detached = slots.releaseAll()
        assertEquals(listOf(GamepadSnapshot.detached(0), GamepadSnapshot.detached(1)), detached)
        assertTrue(slots.releaseAll().isEmpty())
        assertNull(slots.slotOf(20))
        assertNull(slots.slotOf(GamepadBridge.VIRTUAL_DEVICE_ID))
    }

    @Test fun neutralizeAllKeepsSlotsAndZeroesState() {
        val slots = GamepadSlots()
        slots.onKey(30, GamepadBridge.KEYCODE_BUTTON_A, true)
        slots.onMotion(31, 1f, 1f, 1f, 1f, 1f, 1f, 1f, 1f)
        slots.onKey(31, GamepadBridge.KEYCODE_BUTTON_L2, true)

        assertEquals(listOf(GamepadSnapshot.neutral(0), GamepadSnapshot.neutral(1)), slots.neutralizeAll())
        assertEquals(0, slots.slotOf(30))
        assertEquals(1, slots.slotOf(31))
        assertEquals(GamepadSnapshot.neutral(1), slots.connect(31))

        slots.onKey(30, GamepadBridge.KEYCODE_BUTTON_B, true)
        assertEquals(GamepadSnapshot.neutral(0), slots.neutralize(30))
        assertNull(slots.neutralize(99))
        assertNull(slots.slotOf(99))
    }

    @Test fun connectAnnouncesNeutralPadOnceAndRespectsSlotLimit() {
        val slots = GamepadSlots()
        val first = slots.connect(40)!!
        assertEquals(GamepadSnapshot.neutral(0), first)
        assertTrue(first.attached)
        assertEquals(first, slots.connect(40))
        for (id in 41..43) assertEquals(id - 40, slots.connect(id)!!.slot)
        assertNull(slots.connect(44))
        assertNull(slots.slotOf(44))

        val pressed = slots.onKey(40, GamepadBridge.KEYCODE_BUTTON_A, true)
        assertEquals(pressed, slots.connect(40))
    }

    @Test fun virtualPadAttachesWhenShownAndDetachesWhenHidden() {
        val slots = GamepadSlots()
        assertEquals(GamepadSnapshot.neutral(0), slots.connect(GamepadBridge.VIRTUAL_DEVICE_ID))
        slots.virtualButton(GamepadBridge.A, true)
        assertEquals(GamepadSnapshot.detached(0), slots.disconnect(GamepadBridge.VIRTUAL_DEVICE_ID))
        // A late touch release after hiding must not plug the pad back in.
        assertNull(slots.virtualButton(GamepadBridge.A, false))
        assertNull(slots.slotOf(GamepadBridge.VIRTUAL_DEVICE_ID))
        assertEquals(GamepadSnapshot.neutral(0), slots.connect(GamepadBridge.VIRTUAL_DEVICE_ID))
    }

    @Test fun rumbleParserHandlesUnsignedBytesAndValidation() {
        assertNull(RumbleParser.parse(byteArrayOf()))
        assertNull(RumbleParser.parse(byteArrayOf(0, 10)))
        assertNull(RumbleParser.parse(byteArrayOf(0, 10, 20, 30)))
        assertNull(RumbleParser.parse(byteArrayOf(4, 10, 20)))
        assertNull(RumbleParser.parse(byteArrayOf(0xFF.toByte(), 10, 20)))

        val stop = RumbleParser.parse(byteArrayOf(2, 0, 0))!!
        assertEquals(2, stop.slot)
        assertEquals(0, stop.left)
        assertEquals(0, stop.right)
        assertEquals(0L, stop.durationMs)
        assertEquals(0, RumbleParser.amplitude(stop.left, stop.right))

        val strong = RumbleParser.parse(byteArrayOf(3, 0x80.toByte(), 0xFF.toByte()))!!
        assertEquals(3, strong.slot)
        assertEquals(128, strong.left)
        assertEquals(255, strong.right)
        assertEquals(500L, strong.durationMs)
        assertEquals(255, RumbleParser.amplitude(strong.left, strong.right))

        val leftOnly = RumbleParser.parse(byteArrayOf(0, 200.toByte(), 0))!!
        assertEquals(200, leftOnly.left)
        assertEquals(0, leftOnly.right)
        assertEquals(500L, leftOnly.durationMs)
        assertEquals(200, RumbleParser.amplitude(leftOnly.left, leftOnly.right))
    }
}
