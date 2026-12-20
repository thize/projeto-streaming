package local.stream

/** A release belongs to the device and button that started the press. */
internal class HeldKeys {
    private data class Axes(val directions: Int, val dx: Int, val dy: Int)
    private val sticks = mutableMapOf<Int, Axes>()
    var rightX = 0
        private set
    var rightY = 0
        private set
    private var touch = 0
    private val physical = mutableMapOf<Pair<Int,Int>,Int>()
    var mask = 0
        private set

    private fun refresh() {
        mask = physical.values.fold(touch, Int::or)
        rightX = 0
        rightY = 0
        for (axes in sticks.values) {
            mask = mask or axes.directions
            rightX += axes.dx
            rightY += axes.dy
        }
        // Multiple controllers must not exceed one stick's full speed.
        rightX = rightX.coerceIn(-22, 22)
        rightY = rightY.coerceIn(-22, 22)
    }

    fun joystick(device: Int, h: Float, v: Float, z: Float, rz: Float, absolute: Boolean) {
        val directions = (if (v < -0.35f) 1 else if (v > 0.35f) 4 else 0) or
            (if (h < -0.35f) 2 else if (h > 0.35f) 8 else 0)
        fun delta(value: Float) = if (!absolute && kotlin.math.abs(value) > 0.15f)
            (value.coerceIn(-1f, 1f) * 22).toInt() else 0
        val axes = Axes(directions, delta(z), delta(rz))
        if (directions == 0 && axes.dx == 0 && axes.dy == 0) sticks.remove(device)
        else sticks[device] = axes
        refresh()
    }

    fun finger(bit: Int, down: Boolean) {
        touch = if (down) touch or bit else touch and bit.inv()
        refresh()
    }

    fun key(device: Int, code: Int, bit: Int, down: Boolean) {
        val source = device to code
        if (down) physical[source] = bit else physical.remove(source)
        refresh()
    }

    fun disconnect(device: Int) {
        sticks.remove(device)
        physical.keys.removeAll { it.first == device }
        refresh()
    }

    fun clear() {
        sticks.clear()
        physical.clear()
        touch = 0
        refresh()
    }
}
