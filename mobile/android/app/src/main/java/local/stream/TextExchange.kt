package local.stream

import java.nio.charset.CharacterCodingException

/** Per-worker authorization and review tokens. No clipboard, draft or persistent state. */
internal class TextExchange(val requested: Boolean) {
    companion object {
        const val MAX_BYTES = 16 * 1024
        fun encode(value: String): ByteArray? {
            if (value.length !in 1..MAX_BYTES || '\u0000' in value) return null
            return try {
                value.encodeToByteArray(throwOnInvalidSequence = true).takeIf { it.size <= MAX_BYTES }
            } catch (_: CharacterCodingException) { null }
        }
    }

    class Review internal constructor(internal val revision: Long)
    private var granted = false
    private var denied = false
    private var connected = false
    private var paused = false
    private var inbox: String? = null
    private var revision = 0L
    private var current: Review? = null

    @Synchronized fun permission(on: Boolean) {
        if (!on) revoke()
        else if (requested && !denied && !connected) granted = true
    }

    @Synchronized fun connect() {
        connected = true
        if (!granted) revoke()
    }

    @Synchronized fun revoke() {
        denied = true
        granted = false
        clear()
    }

    @Synchronized fun pause(value: Boolean) {
        paused = value
        if (value) clear()
    }

    private fun clear() {
        inbox = null
        current = null
    }

    @Synchronized fun available() = connected && granted && !paused
    @Synchronized fun unread() = available() && inbox != null

    @Synchronized fun receive(bytes: ByteArray): Boolean {
        if (!available() || bytes.size !in 1..MAX_BYTES || 0.toByte() in bytes) return false
        inbox = try {
            bytes.decodeToString(throwOnInvalidSequence = true)
        } catch (_: CharacterCodingException) { return false }
        // Identical content sent twice still requires a new review.
        revision++
        return true
    }

    @Synchronized fun open(): Review? {
        if (!available()) return null
        return Review(revision).also { current = it }
    }

    @Synchronized fun dismiss(review: Review) {
        if (current === review) current = null
    }

    @Synchronized fun changed(review: Review) = current !== review || review.revision != revision
    @Synchronized fun preview(review: Review) = if (changed(review)) null else inbox

    // Only consume the exact snapshot shown when the user approved the action.
    @Synchronized fun take(review: Review): String? {
        val value = preview(review) ?: return null
        inbox = null
        return value
    }

    @Synchronized fun send(review: Review, draft: String, enqueue: (ByteArray) -> Boolean): Boolean {
        if (!available() || current !== review) return false
        val bytes = encode(draft) ?: return false
        if (!enqueue(bytes)) return false
        current = null
        return true
    }
}
