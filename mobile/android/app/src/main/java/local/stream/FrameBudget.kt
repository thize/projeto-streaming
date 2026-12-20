package local.stream

/** Throttle display only. Every reference frame still goes through MediaCodec. */
internal class FrameBudget {
    companion object {
        // Android PowerManager values SEVERE=3 and CRITICAL=4, API 29+.
        fun limit(economy: Boolean, saver: Boolean, thermal: Int) = when {
            thermal >= 4 -> 15
            thermal >= 3 || economy || saver -> 30
            else -> 0
        }
    }
    private var rate = 0
    private var next = 0L
    fun present(fps: Int, now: Long): Boolean {
        if (fps == 0) {
            rate = 0
            return true
        }
        val step = 1_000_000_000L/fps
        if (fps != rate || now-next >= step) {
            rate = fps
            next = now+step
            return true
        }
        if (now-next < -2_000_000L) return false
        next += step
        return true
    }
}
