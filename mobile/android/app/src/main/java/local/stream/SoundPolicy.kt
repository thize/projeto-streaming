package local.stream

// A focus gain cannot undo an unplug or an explicit local pause.
internal class SoundPolicy {
    var paused = false
        private set
    var focused = false
        private set
    var manual = false
        private set
    val audible get() = focused && !manual && !paused
    fun focus(granted: Boolean, permanent: Boolean = false) {
        focused = granted
        if (!granted && permanent) manual = true
    }
    fun unplug() { manual = true }
    fun pause(value: Boolean) { paused = value }
    fun retry(granted: Boolean) {
        if (paused) return
        focused = granted
        manual = !granted
    }
}
