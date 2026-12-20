package local.stream

/** One connection only. The Android permission itself belongs to the OS. */
internal class NextAccess {
    val request = PermissionRequest()
    var camera = false
    var microphone = false
    var library = false
    var exchange = false

    fun summary() = buildList {
        if (library) add("biblioteca")
        if (exchange) add("troca de texto")
        if (camera) add("prévia da câmera")
        if (microphone) add("microfone")
    }.joinToString(", ")

    class Review(val destination: String, val resources: String)
    private var review: Review? = null
    private var credential: String? = null

    fun prepare(ip: String, token: String, resuming: Boolean): Review? {
        request.supersede()
        dismiss()
        if (resuming || token.startsWith("pw:")) clear()
        val resources = summary()
        if (resources.isEmpty()) return null
        credential = token
        return Review(ip,resources).also { review = it }
    }

    // Only the current dialog can consume its credential, exactly once.
    fun confirm(expected: Review): String? {
        if (review !== expected) return null
        val value = credential
        dismiss()
        return value.takeIf { expected.resources == summary() }
    }

    fun dismiss(expected: Review? = null) {
        if (expected != null && review !== expected) return
        review = null
        credential = null
    }

    fun clear(keepSystemRequest: Boolean = false) {
        dismiss()
        if (!keepSystemRequest) request.supersede()
        camera = false
        microphone = false
        library = false
        exchange = false
    }
}
