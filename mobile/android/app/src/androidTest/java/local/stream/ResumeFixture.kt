package local.stream

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle
import java.io.File

/** Test APK only. Seed a synthetic view-only pairing for the emulator's host. */
class ResumeFixture : Instrumentation() {
    private var fixtureName: String? = null

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        fixtureName = arguments?.getString("fixture")
        start()
    }

    override fun onStart() {
        if (fixtureName == "input") return InputFixture(this).run()
        if (fixtureName == "catalog") return CatalogFixture(this).run()
        val fixture = File(targetContext.cacheDir, "resume-test")
        val vault = Vault(targetContext)
        check(vault.hosts.isEmpty())
        check(vault.save("10.0.2.2", fixture.readBytes()))
        check(fixture.delete())
        finish(Activity.RESULT_OK, Bundle())
    }
}
