package local.stream

import android.content.pm.ApplicationInfo
import java.io.File

internal const val LOCAL_FIXTURES = true

/** Only an app-private file can enable a debug session. Intent extras alone cannot. */
internal fun android.app.Activity.localFixture(): LocalFixture? {
    if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) return null
    return readLocalFixture(cacheDir) { intent.getBooleanExtra(it, false) }
}

internal fun readLocalFixture(cacheDir: File, extra: (String) -> Boolean): LocalFixture? {
    val catalog = File(cacheDir, "catalog-loopback")
    val text = File(cacheDir, "text-loopback")
    val file = listOf(catalog, text, File(cacheDir, "loopback")).singleOrNull { it.isFile } ?: return null
    val token = file.readText().trim()
    if (!file.delete() || token.isEmpty()) return null
    return LocalFixture(
        host = when (file) {
            catalog -> "10.0.2.2:56821"
            text -> "10.0.2.2:56822"
            else -> "10.0.2.2"
        },
        token = token,
        library = file == catalog,
        exchange = file == text,
        unplug = extra("unplug"),
        economy = extra("economy"),
        lowLatency = !extra("normalDecoder"),
        audioTrack = extra("audioTrack"),
        replaceSurface = extra("replaceSurface")
    )
}
