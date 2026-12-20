package local.stream

/** Revocation and teardown serialize only short native calls, never the streaming loop. */
internal class CaptureGate(
    private var handle: Long,
    private val revokeNative: (Long, Int) -> Unit
) {
    companion object {
        const val MIC = 1
        const val CAMERA = 2
        const val BOTH = MIC or CAMERA
    }

    @Volatile private var revoked = 0

    init { require(handle != 0L) }

    fun allowed(mask: Int) = revoked and mask == 0

    @Synchronized fun revoke(mask: Int) {
        val fresh = mask and BOTH and revoked.inv()
        if (handle == 0L || fresh == 0) return
        revoked = revoked or fresh
        revokeNative(handle, fresh)
    }

    @Synchronized fun submit(sensor: Int, send: (Long) -> Unit) {
        if (handle != 0L && allowed(sensor)) send(handle)
    }

    @Synchronized fun close(free: (Long) -> Unit) {
        val current = handle
        if (current == 0L) return
        revoked = BOTH
        handle = 0L
        free(current)
    }
}
