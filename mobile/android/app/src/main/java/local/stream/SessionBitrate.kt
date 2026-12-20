package local.stream

/** One Worker owns these readouts. Neither the host's target nor the measured
 * transport rate is a user preference. Older hosts provide no target. */
internal class SessionBitrate {
    private companion object {
        val measured = Regex("([0-9]{1,10}) kbps")
        val announced = Regex("([0-9]{3,6}) (initial|congestion|stable)")
    }

    private var received: Int? = null
    private var target: Int? = null
    private var reason = ""

    fun receive(text: String) {
        received = measured.matchEntire(text)?.groupValues?.get(1)?.toIntOrNull() ?: return
    }

    fun announce(text: String): Boolean {
        val (number, cause) = announced.matchEntire(text)?.destructured ?: return false
        val kbps = number.toInt()
        if (kbps !in 500..100_000) return false
        reason = when (cause) {
            "initial" -> "Meta inicial do computador"
            "congestion" -> "Redução por perdas ou fila persistente"
            "stable" -> "Aumento após seis amostras estáveis"
            else -> return false
        }
        target = kbps
        return true
    }

    fun summary() = buildString {
        received?.let { append(" · $it kbps recebidos") }
        target?.let { append(" · meta $it kbps") }
    }

    fun details() = buildString {
        received?.let { append("\nTaxa recebida · $it kbps") }
        target?.let { append("\nMeta desta sessão · $it kbps\n$reason") }
    }
}
