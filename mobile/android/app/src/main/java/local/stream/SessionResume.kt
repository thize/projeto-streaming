package local.stream

/** Activity-local. Only the address survives an interruption, never grants or tokens. */
internal class SessionResume {
    private var candidate: String? = null
    private var started = false
    private var suggestion: String? = null

    fun begin(ip: String, explicitCredential: Boolean) {
        clear()
        if (!explicitCredential && ip.isNotEmpty()) candidate = ip
    }

    fun connected(ip: String, saved: Set<String>) {
        started = candidate == ip && ip in saved
    }

    fun interrupted(saved: Set<String>) {
        val ip = candidate ?: return
        suggestion = ip.takeIf { started && it in saved }
        ended()
    }

    // Event 23 precedes error 8 only on a retryable transport interruption.
    fun ended() {
        candidate = null
        started = false
    }

    fun offered(saved: Set<String>): String? {
        if (suggestion !in saved) suggestion = null
        return suggestion
    }

    fun clear() {
        ended()
        suggestion = null
    }
}

// Rust treats an empty credential as a request to start pairing.
internal fun sessionCredential(token: String, requireSaved: Boolean, read: () -> String): String {
    if (!requireSaved) return token.ifEmpty(read)
    return read().also { check(it.isNotBlank()) }
}
