package local.stream.tv

/** Pointer speed for a D-pad: a short press nudges, holding accelerates. */
internal class PointerMotion {
    private var mask = 0
    private var since = 0L
    private var last = 0L
    private var restX = 0f
    private var restY = 0f
    val moving get() = mask != 0

    /** Returns the first nudge when this direction starts a movement, or null. */
    fun press(direction: Int, now: Long): Pair<Int, Int>? {
        if (mask and direction != 0) return null
        val starting = mask == 0
        mask = mask or direction
        if (!starting) return null
        since = now
        last = now
        restX = 0f
        restY = 0f
        return axis(LEFT, RIGHT) * NUDGE to axis(UP, DOWN) * NUDGE
    }

    fun release(direction: Int) {
        mask = mask and direction.inv()
    }

    fun clear() {
        mask = 0
    }

    fun tick(now: Long): Pair<Int, Int> {
        if (mask == 0) return 0 to 0
        // A stalled frame must not throw the pointer across the screen.
        val step = speed(now - since) * (now - last).coerceIn(0L, 50L) / 1000f
        last = now
        restX += axis(LEFT, RIGHT) * step
        restY += axis(UP, DOWN) * step
        val x = restX.toInt()
        val y = restY.toInt()
        restX -= x
        restY -= y
        return x to y
    }

    private fun axis(negative: Int, positive: Int) =
        (if (mask and positive != 0) 1 else 0) - (if (mask and negative != 0) 1 else 0)

    companion object {
        const val UP = 1
        const val LEFT = 2
        const val DOWN = 4
        const val RIGHT = 8
        const val NUDGE = 4
        const val SLOW = 160f
        const val FAST = 1600f
        const val RAMP_MS = 1200L

        fun speed(heldMs: Long): Float {
            val part = (heldMs.coerceIn(0L, RAMP_MS)).toFloat() / RAMP_MS
            return SLOW + (FAST - SLOW) * part * part
        }
    }
}
