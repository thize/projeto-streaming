package local.stream.tv

import org.junit.Assert.*
import org.junit.Test

class PointerMotionTest {
    private fun run(motion: PointerMotion, from: Long, to: Long): Pair<Int, Int> {
        var x = 0
        var y = 0
        for (now in from + 16..to step 16) {
            val (dx, dy) = motion.tick(now)
            x += dx
            y += dy
        }
        return x to y
    }

    @Test fun shortPressOnlyNudges() {
        val motion = PointerMotion()
        assertEquals(PointerMotion.NUDGE to 0, motion.press(PointerMotion.RIGHT, 1000))
        motion.release(PointerMotion.RIGHT)
        assertEquals(0 to 0, motion.tick(1016))
        assertFalse(motion.moving)
    }

    @Test fun holdingAcceleratesUpToACeiling() {
        val motion = PointerMotion()
        motion.press(PointerMotion.LEFT, 0)
        val early = -run(motion, 0, 320).first
        run(motion, 320, 1600)
        val late = -run(motion, 1600, 1920).first
        assertTrue("$early $late", late > early * 4)
        assertTrue(late <= (PointerMotion.FAST * 0.32f).toInt() + 1)
        assertEquals(PointerMotion.FAST, PointerMotion.speed(60_000), 0f)
    }

    @Test fun oppositeDirectionsCancelAndDiagonalsMoveBothAxes() {
        val motion = PointerMotion()
        motion.press(PointerMotion.UP, 0)
        assertNull(motion.press(PointerMotion.DOWN, 0))
        assertEquals(0 to 0, run(motion, 0, 320))
        motion.release(PointerMotion.DOWN)
        motion.press(PointerMotion.RIGHT, 320)
        val (x, y) = run(motion, 320, 640)
        assertTrue(x > 0 && y < 0)
    }

    @Test fun stalledFrameDoesNotJumpAndClearStops() {
        val motion = PointerMotion()
        motion.press(PointerMotion.DOWN, 0)
        assertTrue(motion.tick(10_000).second <= (PointerMotion.FAST * 0.05f).toInt())
        motion.clear()
        assertEquals(0 to 0, motion.tick(10_016))
    }
}
