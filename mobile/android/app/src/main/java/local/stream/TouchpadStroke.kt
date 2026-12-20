package local.stream

import kotlin.math.abs

/** Track each finger by ID, even when Android reorders pointers on lift. */
internal class TouchpadStroke(
    private val slop: Float,
    private val scale: Float,
    private val emit: (buttons: Int, dx: Int, dy: Int) -> Unit
) {
    companion object {
        const val HOLD_MS = 400L
        private const val TAP_MS = 250L
    }

    private enum class Mode { IDLE, TAP, PAN, DRAG, SECONDARY }
    private var mode = Mode.IDLE
    private var start = 0L
    private val origins = mutableMapOf<Int, Pair<Float, Float>>()
    private var lastX = 0
    private var lastY = 0
    val waitingForHold get() = mode == Mode.TAP

    fun begin(id: Int, x: Float, y: Float, time: Long) {
        cancel()
        if (!x.isFinite() || !y.isFinite()) return
        start = time
        origins[id] = x to y
        lastX = 0
        lastY = 0
        mode = Mode.TAP
    }

    fun second(id: Int, x: Float, y: Float, time: Long) {
        if (mode != Mode.TAP || id in origins || time - start !in 0..TAP_MS ||
            !x.isFinite() || !y.isFinite()) return cancel()
        origins[id] = x to y
        mode = Mode.SECONDARY
    }

    fun hold() {
        if (!waitingForHold) return
        mode = Mode.DRAG
        emit(1, 0, 0)
    }

    fun move(id: Int, x: Float, y: Float) {
        val (ox, oy) = origins[id] ?: return cancel()
        val dx = x - ox
        val dy = y - oy
        if (!dx.isFinite() || !dy.isFinite() || abs(dx) > 1_000_000 || abs(dy) > 1_000_000) return cancel()
        if (mode == Mode.TAP || mode == Mode.SECONDARY) {
            if (dx*dx + dy*dy <= slop*slop) return
            if (mode == Mode.SECONDARY) return cancel()
            mode = Mode.PAN
        }
        val nextX = (dx * scale).toInt()
        val nextY = (dy * scale).toInt()
        if (nextX != lastX || nextY != lastY) {
            emit(if (mode == Mode.DRAG) 1 else 0, nextX-lastX, nextY-lastY)
            lastX = nextX
            lastY = nextY
        }
    }

    fun lift(id: Int, time: Long, primaryClick: () -> Unit = { emit(1,0,0); emit(0,0,0) }) {
        if (origins.remove(id) == null) return cancel()
        if (origins.isNotEmpty()) return
        val click = when (mode) {
            Mode.TAP -> 1
            Mode.SECONDARY -> 2
            else -> 0
        }
        if (click != 0 && time - start in 0..TAP_MS) {
            if (click == 1) primaryClick()
            else {
                emit(click, 0, 0)
                emit(0, 0, 0)
            }
        }
        cancel()
    }

    fun cancel() {
        val release = mode == Mode.DRAG || mode == Mode.PAN
        mode = Mode.IDLE
        origins.clear()
        if (release) emit(0, 0, 0)
    }
}
