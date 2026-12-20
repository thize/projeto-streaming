package local.stream

internal enum class AccessForm {
    APPROVAL, PASSWORD, INVITATION;

    /** Only approval may request a saved registration or a fresh pairing. */
    fun code(raw: String): String? = when (this) {
        APPROVAL -> ""
        PASSWORD -> if (raw.length in 12..128 && raw.all { it.code in 33..126 }) "pw:$raw" else null
        INVITATION -> raw.trim().removePrefix("pairing ").takeIf { invitation ->
            invitation.isNotEmpty() && invitation != "pairing" && !invitation.startsWith("pw:") &&
                invitation.length < 4096 && invitation.all { it.code in 33..126 }
        }
    }
}
