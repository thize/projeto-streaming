package local.stream

import android.app.Activity
import android.app.Dialog
import android.app.Instrumentation
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import android.view.View
import java.io.File

/** Observe local commands in the debug APK. The demo host never acts on input. */
class InputFixture(private val runner: Instrumentation) {
    private fun await(label: String, condition: () -> Boolean) {
        val end = SystemClock.elapsedRealtime() + 20000
        while (SystemClock.elapsedRealtime() < end) {
            var ok = false
            runner.runOnMainSync { ok = condition() }
            if (ok) return
            SystemClock.sleep(25)
        }
        error("Timeout waiting for $label")
    }

    fun run() {
        val result = runCatching {
            val activity = runner.startActivitySync(Intent(runner.targetContext, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as MainActivity
            fun field(name: String) = MainActivity::class.java.getDeclaredField(name)
                .apply { isAccessible = true }.get(activity)
            val held = field("held") as HeldKeys
            val state = File(runner.targetContext.cacheDir, "input-phase")
            await("live video") { (field("pauseButton") as? View)?.isShown == true && activity.hasWindowFocus() }
            runner.exerciseTouchpad(activity)
            state.writeText("ready")
            await("touch E with W+D") { held.mask == 41 }
            lateinit var overlay: Dialog
            runner.runOnMainSync {
                overlay = Dialog(activity)
                overlay.setTitle("Teste de foco")
                overlay.show()
            }
            await("focus loss") { !activity.hasWindowFocus() && held.mask == 0 }
            state.writeText("cleared")
            await("release") { state.readText() == "released" }
            runner.runOnMainSync { overlay.dismiss() }
            await("focus restored") { activity.hasWindowFocus() && held.mask == 0 }
            state.writeText("restored")
            await("W+D before pause") { held.mask == 9 }
            runner.runOnMainSync { (field("pauseButton") as View).performClick() }
            await("pause") { field("paused") == true && held.mask == 0 && !activity.hasWindowFocus() }
            state.writeText("paused")
            await("resume") { field("paused") == false && activity.hasWindowFocus() && held.mask == 0 }
            state.writeText("resumed")
            await("exit") { field("surface") == null }
        }
        runner.finish(if (result.isSuccess) Activity.RESULT_OK else Activity.RESULT_CANCELED,
            Bundle().apply { putString("result", result.exceptionOrNull()?.toString() ?: "OK") })
    }
}
