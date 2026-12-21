package local.stream

/** Pure-JVM validation, JPEG quality stepping, and consent/rate gating for virtual camera frames. */
internal object VirtualCameraFrame {
    const val WIDTH = 640
    const val HEIGHT = 360
    const val MIN_JPEG = 4
    const val MAX_JPEG = 65535
    const val MIN_INTERVAL_MS = 100L
    val QUALITIES = intArrayOf(72, 45, 20)

    fun isValidJpeg(bytes: ByteArray): Boolean =
        bytes.size in MIN_JPEG..MAX_JPEG &&
            bytes[0] == 0xFF.toByte() &&
            bytes[1] == 0xD8.toByte()

    fun selectQuality(compress: (Int) -> ByteArray?): ByteArray? {
        for (quality in QUALITIES) {
            val bytes = compress(quality) ?: continue
            if (isValidJpeg(bytes)) return bytes
        }
        return null
    }
}

internal class VirtualCameraGate(
    initialAllowed: Boolean = false,
    private val minIntervalMs: Long = VirtualCameraFrame.MIN_INTERVAL_MS
) {
    @Volatile private var allowed = initialAllowed
    private var lastSentMs = Long.MIN_VALUE

    fun isAllowed(): Boolean = allowed

    fun revoke() {
        allowed = false
    }

    fun shouldSend(nowMs: Long): Boolean {
        if (!allowed) return false
        if (lastSentMs != Long.MIN_VALUE && nowMs - lastSentMs < minIntervalMs) return false
        lastSentMs = nowMs
        return true
    }
}
