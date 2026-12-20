package local.stream

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import android.widget.Button
import java.io.File

/** No desktop, credentials or real app launches. The test APK supplies catalog replies. */
class CatalogFixture(private val runner: Instrumentation) {
    fun run() {
        val result = runCatching {
            val activity = runner.startActivitySync(Intent(runner.targetContext, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as MainActivity
            val state = File(activity.cacheDir, "catalog-phase")
            val sent = mutableListOf<Pair<Int, Boolean>>()
            lateinit var dialog: CatalogDialog
            runner.runOnMainSync {
                val entry = Button(activity)
                activity.setContentView(entry)
                dialog = CatalogDialog(activity, entry) { index, close ->
                    sent.add(index to close)
                    true
                }
                entry.setOnClickListener { dialog.show() }
                dialog.receive("""["Editor","Jogo","Notas"]""")
            }
            state.writeText("ready")
            val deadline = SystemClock.elapsedRealtime() + 100000
            while (SystemClock.elapsedRealtime() < deadline) {
                val phase = state.readText()
                if (phase == "done") break
                if (phase in listOf("state","denied","closed")) {
                    val index = if (phase == "state") -1 else 1
                    val owned = if (phase == "closed") "[]" else "[1]"
                    val running = if (phase == "closed") "[0]" else "[0,1]"
                    runner.runOnMainSync {
                        dialog.receive("""{"v":1,"running":$running,"owned":$owned,"result":"$phase","index":$index}""")
                    }
                    state.writeText("shown")
                }
                SystemClock.sleep(50)
            }
            runner.runOnMainSync { dialog.dispose() }
            check(state.readText() == "done")
            check(sent == listOf(1 to false, 1 to true))
        }
        runner.finish(if (result.isSuccess) Activity.RESULT_OK else Activity.RESULT_CANCELED,
            Bundle().apply { putString("result", result.exceptionOrNull()?.toString() ?: "OK") })
    }
}
