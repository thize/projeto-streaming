package local.stream

internal data class ComputerProfile(val ip: String, val name: String = "",
    val sound: Boolean? = null, val direct: Boolean? = null) {
    val title get() = name.ifBlank { ip }
    fun normalized(): ComputerProfile {
        val clean = StringBuilder()
        name.codePoints().filter { c ->
            !Character.isISOControl(c) && Character.getType(c) !in setOf(
                Character.FORMAT.toInt(),Character.LINE_SEPARATOR.toInt(),Character.PARAGRAPH_SEPARATOR.toInt())
        }.limit(48).forEach { clean.appendCodePoint(it) }
        return copy(name=clean.toString().trim())
    }
    fun resolve(defaultSound: Boolean, defaultDirect: Boolean) =
        Pair(sound ?: defaultSound, direct ?: defaultDirect)
}
