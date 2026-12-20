package local.stream

import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener

/** One catalog per stream. Indices always refer to the host's original order. */
internal class AppCatalog {
    class Request(val index: Int, val close: Boolean)

    var names = emptyList<String>()
        private set
    var running = emptySet<Int>()
        private set
    var owned = emptySet<Int>()
        private set
    var modern = false
        private set
    var pending: Request? = null
        private set
    var message = ""
        private set

    private fun indices(array: JSONArray): Set<Int> {
        require(array.length() <= names.size)
        val result = mutableSetOf<Int>()
        for (i in 0 until array.length()) {
            val index = array.get(i) as Int
            require(index in names.indices && result.add(index))
        }
        return result
    }

    fun receive(text: String): Boolean = runCatching {
        require(text.length <= 4096)
        val parser = JSONTokener(text)
        val value = parser.nextValue()
        require(parser.nextClean() == 0.toChar())
        when (value) {
            is JSONArray -> {
                require(value.length() in 0..24)
                val titles = List(value.length()) { i ->
                    val name = value.get(i) as String
                    require(name.isNotBlank() && name.none { it.isISOControl() || Character.getType(it) == Character.FORMAT.toInt() })
                    name
                }
                if (titles != names) {
                    names = titles
                    running = emptySet()
                    owned = emptySet()
                    modern = false
                    pending = null
                    message = ""
                }
            }
            is JSONObject -> {
                require(value.get("v") == 1)
                val active = indices(value.getJSONArray("running"))
                val closable = indices(value.getJSONArray("owned"))
                require(active.containsAll(closable))
                val index = value.get("index") as Int
                val result = value.get("result") as String
                require(if (result == "state") index == -1 else index in names.indices)
                val feedback = when (result) {
                    "state" -> ""
                    "opened" -> "Aplicativo aberto."
                    "resumed" -> "Aplicativo retomado."
                    "denied" -> "O Mac recusou o pedido."
                    "failed" -> "O Mac não conseguiu concluir o pedido."
                    "closing" -> "O Mac está fechando o aplicativo."
                    "closed" -> "Aplicativo fechado."
                    "busy" -> "O Mac está ocupado. Tente novamente."
                    "unavailable" -> "Aplicativo indisponível no Mac."
                    else -> error("Unknown catalog result")
                }
                modern = true
                running = active
                owned = closable
                if (index >= 0 && (pending == null || pending?.index == index)) {
                    message = "${names[index]} · $feedback"
                    if (result != "closing") pending = null
                }
            }
            else -> error("Unknown catalog format")
        }
        true
    }.getOrElse {
        // Never keep a close affordance on an unverified snapshot.
        owned = emptySet()
        false
    }

    fun request(index: Int, close: Boolean, send: () -> Boolean): Request? {
        if (pending != null || index !in names.indices || close && index !in owned) return null
        val name = names[index]
        if (!send()) {
            message = "Não foi possível enviar o pedido ao Mac."
            return null
        }
        if (!modern) {
            message = "$name · Pedido enviado. Confira no Mac se o aplicativo abriu."
            return null
        }
        val request = Request(index, close)
        pending = request
        message = "$name · Aguardando resposta do Mac."
        return request
    }

    fun timeout(request: Request) {
        if (pending !== request) return
        pending = null
        message = "O Mac não respondeu a tempo. Confira o aplicativo antes de tentar novamente."
    }
}
