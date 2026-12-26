package local.stream.tv

import android.view.KeyEvent

/** What a TV or Fire TV remote key does while a session is on screen. */
internal enum class RemoteAction { UP, DOWN, LEFT, RIGHT, OK, PANEL, BACK, PAGE_UP, PAGE_DOWN, FINE_UP, FINE_DOWN }

/** Wheel units for a scroll button; 120 is one notch and positive goes up. */
internal fun RemoteAction.wheel(): Int = when (this) {
    RemoteAction.PAGE_UP -> 600
    RemoteAction.PAGE_DOWN -> -600
    RemoteAction.FINE_UP -> 120
    RemoteAction.FINE_DOWN -> -120
    else -> 0
}

internal fun remoteAction(keyCode: Int): RemoteAction? = when (keyCode) {
    KeyEvent.KEYCODE_DPAD_UP -> RemoteAction.UP
    KeyEvent.KEYCODE_DPAD_DOWN -> RemoteAction.DOWN
    KeyEvent.KEYCODE_DPAD_LEFT -> RemoteAction.LEFT
    KeyEvent.KEYCODE_DPAD_RIGHT -> RemoteAction.RIGHT
    KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> RemoteAction.OK
    KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_MEDIA_PLAY, KeyEvent.KEYCODE_MEDIA_PAUSE,
    KeyEvent.KEYCODE_MENU -> RemoteAction.PANEL
    KeyEvent.KEYCODE_BACK -> RemoteAction.BACK
    KeyEvent.KEYCODE_CHANNEL_UP, KeyEvent.KEYCODE_PAGE_UP -> RemoteAction.PAGE_UP
    KeyEvent.KEYCODE_CHANNEL_DOWN, KeyEvent.KEYCODE_PAGE_DOWN -> RemoteAction.PAGE_DOWN
    KeyEvent.KEYCODE_MEDIA_REWIND -> RemoteAction.FINE_UP
    KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> RemoteAction.FINE_DOWN
    else -> null
}

/**
 * One button standing in for a mouse. A press clicks, a long press clicks with the right button and a
 * second press held right after a click drags until the next press: remotes rarely report two keys at once.
 */
internal class OkButton(private val emit: (buttons: Int) -> Unit) {
    private var pressedAt = -1L
    private var clickedAt = Long.MIN_VALUE / 2
    private var second = false
    private var spent = false
    var dragging = false
        private set
    val waiting get() = pressedAt >= 0 && !spent && !dragging

    fun down(now: Long) {
        if (dragging) {
            dragging = false
            emit(0)
            return
        }
        if (pressedAt >= 0) return
        pressedAt = now
        spent = false
        second = now - clickedAt <= DOUBLE_MS
        if (second) emit(1)
    }

    /** Call LONG_MS after down. */
    fun hold(now: Long) {
        if (!waiting || now - pressedAt < LONG_MS) return
        if (second) dragging = true
        else {
            emit(2)
            emit(0)
            spent = true
        }
    }

    fun up(now: Long) {
        if (pressedAt < 0) return
        pressedAt = -1
        if (dragging || spent) return
        if (second) {
            emit(0)
            clickedAt = Long.MIN_VALUE / 2
        } else {
            emit(1)
            emit(0)
            clickedAt = now
        }
    }

    fun cancel() {
        val held = dragging || (second && pressedAt >= 0)
        pressedAt = -1
        dragging = false
        second = false
        clickedAt = Long.MIN_VALUE / 2
        if (held) emit(0)
    }

    companion object {
        const val LONG_MS = 500L
        const val DOUBLE_MS = 300L
    }
}
