package local.stream

import kotlin.math.roundToInt

/** Pure-JVM Xbox 360 gamepad state, slot allocator, and rumble parser (zero Android imports). */
internal data class GamepadSnapshot(
    val slot: Int,
    val buttons: Int,
    val lt: Int,
    val rt: Int,
    val lx: Int,
    val ly: Int,
    val rx: Int,
    val ry: Int,
    val attached: Boolean = true
) {
    companion object {
        fun neutral(slot: Int) = GamepadSnapshot(slot, 0, 0, 0, 0, 0, 0, 0)
        fun detached(slot: Int) = neutral(slot).copy(attached = false)
    }
}

internal object GamepadBridge {
    const val MAX_SLOTS = 4
    const val VIRTUAL_DEVICE_ID = -1

    // XInput button bitmasks
    const val DPAD_UP = 0x0001
    const val DPAD_DOWN = 0x0002
    const val DPAD_LEFT = 0x0004
    const val DPAD_RIGHT = 0x0008
    const val START = 0x0010
    const val BACK = 0x0020
    const val LTHUMB = 0x0040
    const val RTHUMB = 0x0080
    const val LB = 0x0100
    const val RB = 0x0200
    const val GUIDE = 0x0400
    const val A = 0x1000
    const val B = 0x2000
    const val X = 0x4000
    const val Y = 0x8000

    // Android KeyEvent.KEYCODE_* integer constants
    const val KEYCODE_DPAD_UP = 19
    const val KEYCODE_DPAD_DOWN = 20
    const val KEYCODE_DPAD_LEFT = 21
    const val KEYCODE_DPAD_RIGHT = 22
    const val KEYCODE_BUTTON_A = 96
    const val KEYCODE_BUTTON_B = 97
    const val KEYCODE_BUTTON_X = 99
    const val KEYCODE_BUTTON_Y = 100
    const val KEYCODE_BUTTON_L1 = 102
    const val KEYCODE_BUTTON_R1 = 103
    const val KEYCODE_BUTTON_L2 = 104
    const val KEYCODE_BUTTON_R2 = 105
    const val KEYCODE_BUTTON_THUMBL = 106
    const val KEYCODE_BUTTON_THUMBR = 107
    const val KEYCODE_BUTTON_START = 108
    const val KEYCODE_BUTTON_SELECT = 109
    const val KEYCODE_BUTTON_MODE = 110

    fun isDpadKey(keyCode: Int): Boolean =
        keyCode == KEYCODE_DPAD_UP ||
            keyCode == KEYCODE_DPAD_DOWN ||
            keyCode == KEYCODE_DPAD_LEFT ||
            keyCode == KEYCODE_DPAD_RIGHT

    fun isGamepadButton(keyCode: Int): Boolean =
        keyCode == KEYCODE_BUTTON_L2 ||
            keyCode == KEYCODE_BUTTON_R2 ||
            mapButton(keyCode) != 0

    fun mapButton(keyCode: Int): Int = when (keyCode) {
        KEYCODE_BUTTON_A -> A
        KEYCODE_BUTTON_B -> B
        KEYCODE_BUTTON_X -> X
        KEYCODE_BUTTON_Y -> Y
        KEYCODE_BUTTON_L1 -> LB
        KEYCODE_BUTTON_R1 -> RB
        KEYCODE_BUTTON_THUMBL -> LTHUMB
        KEYCODE_BUTTON_THUMBR -> RTHUMB
        KEYCODE_BUTTON_START -> START
        KEYCODE_BUTTON_SELECT -> BACK
        KEYCODE_BUTTON_MODE -> GUIDE
        else -> 0
    }

    fun mapDpad(keyCode: Int): Int = when (keyCode) {
        KEYCODE_DPAD_UP -> DPAD_UP
        KEYCODE_DPAD_DOWN -> DPAD_DOWN
        KEYCODE_DPAD_LEFT -> DPAD_LEFT
        KEYCODE_DPAD_RIGHT -> DPAD_RIGHT
        else -> 0
    }

    fun toTrigger(value: Float): Int {
        if (value.isNaN()) return 0
        return (value.coerceIn(0f, 1f) * 255f).roundToInt().coerceIn(0, 255)
    }

    fun toStick(value: Float, invert: Boolean): Int {
        if (value.isNaN()) return 0
        val clamped = value.coerceIn(-1f, 1f)
        val oriented = if (invert) -clamped else clamped
        val scaled = if (oriented < 0f) oriented * 32768f else oriented * 32767f
        return scaled.roundToInt().coerceIn(-32768, 32767)
    }
}

internal class GamepadSlots {
    private class DeviceState(val slot: Int) {
        var buttons = 0
        var dpadKeys = 0
        var hatX = 0f
        var hatY = 0f
        var lTrigger = 0f
        var rTrigger = 0f
        var l2Down = false
        var r2Down = false
        var lx = 0f
        var ly = 0f
        var rx = 0f
        var ry = 0f

        fun snapshot(): GamepadSnapshot {
            val hatBits = (if (hatX <= -0.5f) GamepadBridge.DPAD_LEFT else 0) or
                (if (hatX >= 0.5f) GamepadBridge.DPAD_RIGHT else 0) or
                (if (hatY <= -0.5f) GamepadBridge.DPAD_UP else 0) or
                (if (hatY >= 0.5f) GamepadBridge.DPAD_DOWN else 0)
            return GamepadSnapshot(
                slot = slot,
                buttons = (buttons or dpadKeys or hatBits) and 0xFFFF,
                lt = if (l2Down) 255 else GamepadBridge.toTrigger(lTrigger),
                rt = if (r2Down) 255 else GamepadBridge.toTrigger(rTrigger),
                lx = GamepadBridge.toStick(lx, invert = false),
                ly = GamepadBridge.toStick(ly, invert = true),
                rx = GamepadBridge.toStick(rx, invert = false),
                ry = GamepadBridge.toStick(ry, invert = true),
            )
        }
    }

    private val devices = mutableMapOf<Int, DeviceState>()
    private val slotUsed = BooleanArray(GamepadBridge.MAX_SLOTS)

    fun slotOf(deviceId: Int): Int? = devices[deviceId]?.slot

    fun deviceIdForSlot(slot: Int): Int? =
        devices.entries.firstOrNull { it.value.slot == slot }?.key

    private fun acquire(deviceId: Int): DeviceState? {
        devices[deviceId]?.let { return it }
        val free = slotUsed.indexOfFirst { !it }
        if (free < 0) return null
        slotUsed[free] = true
        return DeviceState(free).also { devices[deviceId] = it }
    }

    private fun cleanUnit(value: Float): Float = if (value.isNaN()) 0f else value.coerceIn(-1f, 1f)
    private fun cleanTrigger(value: Float): Float = if (value.isNaN()) 0f else value.coerceIn(0f, 1f)

    fun onKey(deviceId: Int, keyCode: Int, down: Boolean): GamepadSnapshot? {
        val dpadBit = GamepadBridge.mapDpad(keyCode)
        val buttonBit = GamepadBridge.mapButton(keyCode)
        val isL2 = keyCode == GamepadBridge.KEYCODE_BUTTON_L2
        val isR2 = keyCode == GamepadBridge.KEYCODE_BUTTON_R2
        if (dpadBit == 0 && buttonBit == 0 && !isL2 && !isR2) return null
        val state = if (down) acquire(deviceId) ?: return null else devices[deviceId] ?: return null
        when {
            dpadBit != 0 -> state.dpadKeys = if (down) state.dpadKeys or dpadBit else state.dpadKeys and dpadBit.inv()
            buttonBit != 0 -> state.buttons = if (down) state.buttons or buttonBit else state.buttons and buttonBit.inv()
            isL2 -> state.l2Down = down
            isR2 -> state.r2Down = down
        }
        return state.snapshot()
    }

    fun onMotion(
        deviceId: Int,
        lx: Float,
        ly: Float,
        rx: Float,
        ry: Float,
        hatX: Float,
        hatY: Float,
        lTrigger: Float,
        rTrigger: Float,
        brake: Float = 0f,
        gas: Float = 0f
    ): GamepadSnapshot? {
        val state = acquire(deviceId) ?: return null
        state.lx = cleanUnit(lx)
        state.ly = cleanUnit(ly)
        state.rx = cleanUnit(rx)
        state.ry = cleanUnit(ry)
        state.hatX = cleanUnit(hatX)
        state.hatY = cleanUnit(hatY)
        state.lTrigger = maxOf(cleanTrigger(lTrigger), cleanTrigger(brake))
        state.rTrigger = maxOf(cleanTrigger(rTrigger), cleanTrigger(gas))
        return state.snapshot()
    }

    fun virtualButton(bit: Int, down: Boolean): GamepadSnapshot? {
        val masked = bit and 0xFFFF
        if (masked == 0) return null
        val state = if (down) acquire(GamepadBridge.VIRTUAL_DEVICE_ID) ?: return null
        else devices[GamepadBridge.VIRTUAL_DEVICE_ID] ?: return null
        state.buttons = if (down) state.buttons or masked else state.buttons and masked.inv()
        return state.snapshot()
    }

    fun virtualTrigger(left: Boolean, down: Boolean): GamepadSnapshot? {
        val state = if (down) acquire(GamepadBridge.VIRTUAL_DEVICE_ID) ?: return null
        else devices[GamepadBridge.VIRTUAL_DEVICE_ID] ?: return null
        if (left) state.l2Down = down else state.r2Down = down
        return state.snapshot()
    }

    fun connect(deviceId: Int): GamepadSnapshot? = acquire(deviceId)?.snapshot()

    fun neutralize(deviceId: Int): GamepadSnapshot? {
        val slot = devices[deviceId]?.slot ?: return null
        return DeviceState(slot).also { devices[deviceId] = it }.snapshot()
    }

    fun neutralizeAll(): List<GamepadSnapshot> =
        devices.keys.toList().mapNotNull(::neutralize).sortedBy { it.slot }

    fun disconnect(deviceId: Int): GamepadSnapshot? {
        val removed = devices.remove(deviceId) ?: return null
        slotUsed[removed.slot] = false
        return GamepadSnapshot.detached(removed.slot)
    }

    fun releaseAll(): List<GamepadSnapshot> {
        val detached = devices.values.map { GamepadSnapshot.detached(it.slot) }.sortedBy { it.slot }
        devices.clear()
        slotUsed.fill(false)
        return detached
    }
}

internal data class RumbleCommand(
    val slot: Int,
    val left: Int,
    val right: Int,
    val durationMs: Long
)

internal object RumbleParser {
    const val MAX_DURATION_MS = 500L

    fun amplitude(left: Int, right: Int): Int =
        maxOf(left.coerceIn(0, 255), right.coerceIn(0, 255))

    fun parse(data: ByteArray): RumbleCommand? {
        if (data.size != 3) return null
        val slot = data[0].toInt() and 0xFF
        if (slot !in 0 until GamepadBridge.MAX_SLOTS) return null
        val left = data[1].toInt() and 0xFF
        val right = data[2].toInt() and 0xFF
        val durationMs = if (left == 0 && right == 0) 0L else MAX_DURATION_MS
        return RumbleCommand(slot, left, right, durationMs)
    }
}
