package local.stream

import android.os.Build
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration

internal class RemoteTouchpad(
    private val view: View,
    private val enabled: () -> Boolean,
    emit: (Int, Int, Int) -> Unit
) : View.OnTouchListener {
    private val stroke = TouchpadStroke(
        ViewConfiguration.get(view.context).scaledTouchSlop.toFloat(),
        2f / view.resources.displayMetrics.density,
        emit
    )
    private val hold = Runnable {
        if (enabled() && view.isShown) stroke.hold() else cancel()
    }

    fun cancel() {
        view.removeCallbacks(hold)
        stroke.cancel()
    }

    override fun onTouch(v: View, event: MotionEvent): Boolean {
        if (!enabled() || event.actionMasked == MotionEvent.ACTION_CANCEL ||
            event.pointerCount > 2 ||
            (Build.VERSION.SDK_INT >= 33 && event.flags and MotionEvent.FLAG_CANCELED != 0)) {
            cancel()
            return true
        }
        val index = event.actionIndex
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                cancel()
                stroke.begin(event.getPointerId(0), event.x, event.y, event.eventTime)
                view.postDelayed(hold, TouchpadStroke.HOLD_MS)
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                val first = 1 - index
                stroke.move(event.getPointerId(first), event.getX(first), event.getY(first))
                stroke.second(event.getPointerId(index), event.getX(index), event.getY(index), event.eventTime)
            }
            MotionEvent.ACTION_MOVE, MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_UP -> {
                for (i in 0 until event.pointerCount) {
                    val id = event.getPointerId(i)
                    for (h in 0 until event.historySize)
                        stroke.move(id, event.getHistoricalX(i, h), event.getHistoricalY(i, h))
                    stroke.move(id, event.getX(i), event.getY(i))
                }
                if (event.actionMasked != MotionEvent.ACTION_MOVE)
                    stroke.lift(event.getPointerId(index), event.eventTime) { v.performClick() }
            }
            else -> cancel()
        }
        if (!stroke.waitingForHold) view.removeCallbacks(hold)
        return true
    }
}
