package local.stream

/** Only these global settings travel between devices. */
internal data class PlaybackPreferences(val sound: Boolean, val direct: Boolean, val order: String) {
    init { require(validOrder(order)) }

    val code get() = "STREAM1-" + (if (sound) "1" else "0") + (if (direct) "1" else "0") + "-" + order

    fun forComputer(profile: ComputerProfile) = profile.resolve(sound, direct)

    companion object {
        private const val DEFAULT_ORDER = "0123456"
        private val format = Regex("STREAM1-([01])([01])-([0-6]{7})")
        private fun validOrder(value: String) =
            value.length == DEFAULT_ORDER.length && DEFAULT_ORDER.all { it in value }

        fun parse(code: String): PlaybackPreferences? {
            val (sound, direct, order) = format.matchEntire(code)?.destructured ?: return null
            if (!validOrder(order)) return null
            return PlaybackPreferences(sound == "1", direct == "1", order)
        }

        fun fromSettings(settings: Map<String, *>) = PlaybackPreferences(
            settings["sound"] as? Boolean ?: true,
            settings["direct"] as? Boolean ?: true,
            (settings["order"] as? String)?.takeIf(::validOrder) ?: DEFAULT_ORDER
        )
    }
}
