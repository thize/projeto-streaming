package local.stream

/** Keep the OS request distinct from authorization for a particular next session. */
internal class PermissionRequest {
    private var pending: String? = null
    private var applicable = false

    fun begin(permission: String): Boolean {
        // Do not reuse a launcher before its previous result has been consumed.
        if (pending != null) return false
        pending = permission
        applicable = true
        return true
    }

    fun supersede() { applicable = false }

    fun consume(permission: String): Boolean {
        if (pending != permission) return false
        pending = null
        return applicable.also { applicable = false }
    }
}
