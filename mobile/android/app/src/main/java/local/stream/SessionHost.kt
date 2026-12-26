package local.stream

import android.app.Activity

/** What a session needs from the screen that owns it. Phone and TV activities implement it. */
internal interface SessionHost {
    val activity: Activity
    val nextAccess: NextAccess
    val vault: Vault
    val listen: Boolean
    val lowLatency: Boolean
    val economy: Boolean
    val fixtureAudioTrack: Boolean
    fun frameLimit(): Int
    fun picture(): Picture.Request
    fun event(source: Worker, kind: Int, text: String)
    fun rumble(source: Worker, cmd: RumbleCommand)
    fun testSurface(source: Worker)
}
