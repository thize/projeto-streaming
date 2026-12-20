package local.stream

import org.junit.Assert.assertEquals
import org.junit.Test

class HeldKeysTest {
    @Test fun touchAndKeyboardReleaseIndependently() {
        val held = HeldKeys()
        held.finger(1,true)
        held.key(1,51,1,true)
        held.key(1,51,1,false)
        assertEquals(1,held.mask)
        held.key(1,51,1,true)
        held.finger(1,false)
        assertEquals(1,held.mask)
        held.clear()
        assertEquals(0,held.mask)
    }

    @Test fun unplugReleasesOnlyThatController() {
        val held = HeldKeys()
        held.finger(16,true)
        held.key(2,51,1,true)
        held.key(3,51,1,true)
        held.key(2,32,8,true)
        held.disconnect(2)
        assertEquals(17,held.mask)
        held.disconnect(3)
        assertEquals(16,held.mask)
    }

    @Test fun aliasesAndRepeatsDoNotLatch() {
        val held = HeldKeys()
        held.key(4,19,1,true)
        repeat(10) { held.key(4,51,1,true) }
        held.key(4,19,1,false)
        assertEquals(1,held.mask)
        held.key(4,51,1,false)
        assertEquals(0,held.mask)
    }

    @Test fun anotherControllerReturningToNeutralDoesNotReleaseFirst() {
        val held = HeldKeys()
        held.joystick(1,0f,-1f,0.5f,0f,false)
        held.joystick(2,1f,0f,0f,-1f,false)
        assertEquals(9,held.mask)
        assertEquals(11,held.rightX)
        assertEquals(-22,held.rightY)
        held.joystick(2,0f,0f,0f,0f,false)
        assertEquals(1,held.mask)
        assertEquals(11,held.rightX)
        assertEquals(0,held.rightY)
    }

    @Test fun unplugDropsBothAxesAndButtonsButKeepsTouchAndKeyboard() {
        val held = HeldKeys()
        held.finger(1,true)
        held.finger(32,true)
        held.key(2,51,1,true)
        held.key(1,32,8,true)
        held.joystick(1,-1f,-1f,1f,1f,false)
        held.joystick(2,0f,1f,1f,0f,false)
        assertEquals(47,held.mask)
        assertEquals(22,held.rightX)
        held.disconnect(1)
        assertEquals(37,held.mask)
        assertEquals(22,held.rightX)
        assertEquals(0,held.rightY)
        held.finger(1,false)
        assertEquals(37,held.mask)
        held.disconnect(2)
        assertEquals(32,held.mask)
        assertEquals(0,held.rightX)
    }

    @Test fun focusLossClearsAllSourcesAndLateReleasesStayNeutral() {
        val held = HeldKeys()
        held.finger(16,true)
        held.key(2,51,1,true)
        held.joystick(1,1f,1f,1f,-1f,false)
        held.clear()
        held.key(2,51,1,false)
        held.finger(16,false)
        held.disconnect(1)
        assertEquals(0,held.mask)
        assertEquals(0,held.rightX)
        assertEquals(0,held.rightY)
    }

    @Test fun deadZonesAndDirectPointerDoNotDrift() {
        val held = HeldKeys()
        held.joystick(1,-0.35f,0.35f,-0.15f,0.15f,false)
        assertEquals(0,held.mask)
        assertEquals(0,held.rightX)
        assertEquals(0,held.rightY)
        held.joystick(1,1f,-1f,1f,-1f,true)
        assertEquals(9,held.mask)
        assertEquals(0,held.rightX)
        assertEquals(0,held.rightY)
    }
}
