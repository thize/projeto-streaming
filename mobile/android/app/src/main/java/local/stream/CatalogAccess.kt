package local.stream

/** Approval is per session. A denial cannot be undone by a late catalog frame. */
internal class CatalogAccess(val requested: Boolean) {
    private var denied = false
    @Volatile var allowed = false
        private set

    fun permission(granted: Boolean) {
        if (!granted) denied = true
        allowed = requested && granted && !denied
    }

    fun connected() {
        // The native core finishes negotiation before it announces the session.
        if (!allowed) denied = true
    }
}
