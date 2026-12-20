package local.stream

import android.app.Activity
import android.app.Instrumentation
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup

/** Dispatch Android events through the production listener on an attached test view. */
internal fun Instrumentation.exerciseTouchpad(activity: Activity) {
    val events = mutableListOf<String>()
    lateinit var view: View
    lateinit var pad: RemoteTouchpad
    var down = 0L
    fun dispatch(action: Int, vararg xs: Float) {
        val now = SystemClock.uptimeMillis()
        if (action == MotionEvent.ACTION_DOWN) down = now
        val properties = Array(xs.size) { i -> MotionEvent.PointerProperties().apply {
            id = 4 + i
            toolType = MotionEvent.TOOL_TYPE_FINGER
        } }
        val coords = Array(xs.size) { i -> MotionEvent.PointerCoords().apply {
            x = xs[i]
            y = 50f
            pressure = 1f
        } }
        val event = MotionEvent.obtain(down,now,action,xs.size,properties,coords,
            0,0,1f,1f,0,0,InputDevice.SOURCE_TOUCHSCREEN,0)
        try { check(view.dispatchTouchEvent(event)) } finally { event.recycle() }
    }
    runOnMainSync {
        view = View(activity)
        activity.addContentView(view,ViewGroup.LayoutParams(400,200))
        pad = RemoteTouchpad(view, { activity.hasWindowFocus() }) { buttons,x,y ->
            events.add(buttons.toString() + if (x != 0 || y != 0) "m" else "")
        }
        view.setOnClickListener { events.add("1"); events.add("0") }
        view.setOnTouchListener(pad)
    }
    waitForIdleSync()
    runOnMainSync {
        dispatch(MotionEvent.ACTION_DOWN,50f)
        dispatch(MotionEvent.ACTION_UP,50f)
        dispatch(MotionEvent.ACTION_DOWN,50f)
        dispatch(MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT),50f,200f)
        dispatch(MotionEvent.ACTION_POINTER_UP or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT),50f,200f)
        dispatch(MotionEvent.ACTION_UP,50f)
        dispatch(MotionEvent.ACTION_DOWN,50f)
        dispatch(MotionEvent.ACTION_MOVE,150f)
        dispatch(MotionEvent.ACTION_UP,150f)
        dispatch(MotionEvent.ACTION_DOWN,50f)
    }
    SystemClock.sleep(650)
    runOnMainSync {
        dispatch(MotionEvent.ACTION_MOVE,150f)
        dispatch(MotionEvent.ACTION_CANCEL,150f)
        dispatch(MotionEvent.ACTION_UP,150f)
        dispatch(MotionEvent.ACTION_DOWN,50f)
        pad.cancel()
        dispatch(MotionEvent.ACTION_UP,50f)
    }
    SystemClock.sleep(500)
    runOnMainSync {
        pad.cancel()
        (view.parent as ViewGroup).removeView(view)
    }
    check(events.joinToString(",") == "1,0,2,0,0m,0,1,1m,0") { events.toString() }
}
