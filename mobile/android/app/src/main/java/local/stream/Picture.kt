package local.stream

/** The picture asked of a registered computer for the next session. Guests do not choose. */
internal data class Picture(val resolution: String = AUTOMATIC, val fps: Int = 60, val mbps: Int = 0) {
    /** The arguments of stream_profile: size 0 is the computer's own, kbps 0 is automatic. */
    data class Request(val width: Int, val height: Int, val fps: Int, val kbps: Int)

    fun request(economy: Boolean, screenFps: Int): Request {
        val (width, height) = when (resolution) {
            COMPUTER -> 0 to 0
            HD -> 1280 to 720
            else -> 1920 to 1080
        }
        val rate = when {
            economy || fps == 30 -> 30
            fps == 120 && screenFps >= 120 -> 120
            else -> 60
        }
        return Request(width, height, rate, if (mbps in RATES) mbps * 1000 else 0)
    }

    companion object {
        const val AUTOMATIC = "auto"
        const val COMPUTER = "computer"
        const val HD = "hd"
        val RATES = listOf(5, 10, 20, 40)

        fun fromSettings(settings: Map<String, *>) = Picture(
            settings["videoResolution"] as? String ?: AUTOMATIC,
            settings["videoFps"] as? Int ?: 60,
            settings["videoMbps"] as? Int ?: 0
        )
    }
}
