package local.stream.tv

import java.io.InputStream
import java.net.Inet4Address
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import java.util.concurrent.Semaphore

/*
 * Lets a phone type the computer's address for the TV. Only an address travels: no code, password or
 * credential. The page lives while the TV shows the QR code, at most two minutes, for one submission.
 */

internal data class Reply(val status: Int, val body: String, val type: String = "text/plain; charset=utf-8")

internal class AddressInvite(
    val key: String = newKey(),
    private val expiresAt: Long,
    private val clock: () -> Long = System::currentTimeMillis,
    private val hosts: () -> Set<String>,
    private val accept: (String) -> Unit
) {
    private var used = false
    private var failures = 0

    @Synchronized
    fun respond(method: String, path: String, host: String?, origin: String?, body: ByteArray): Reply {
        // A foreign name pointing at this device (DNS rebinding) is refused.
        if (host == null || hostName(host) !in hosts()) return Reply(403, "Endereço recusado.")
        if (clock() >= expiresAt) return Reply(410, "O tempo acabou. Gere um novo código na TV.")
        if (used || failures >= MAX_FAILURES) return Reply(410, "Este código já foi usado. Gere outro na TV.")
        if (method == "GET" && path == "/") return Reply(200, PAGE, "text/html; charset=utf-8")
        if (method != "POST" || path != "/send") return Reply(404, "Não encontrado.")
        if (origin != null && origin != "http://$host") return Reply(403, "Endereço recusado.")
        if (body.size > MAX_BODY) return Reply(413, "Conteúdo grande demais.")
        val lines = body.decodeToString().split('\n')
        if (lines.size != 2 || !MessageDigest.isEqual(lines[0].toByteArray(), key.toByteArray())) {
            failures++
            return Reply(403, "Código inválido. Leia o QR novamente.")
        }
        val address = lines[1].trim()
        if (!isAddress(address)) return Reply(400, "Digite o endereço IP do computador, como 192.168.1.10.")
        used = true
        accept(address)
        return Reply(200, "Endereço enviado. Confira a TV.")
    }

    companion object {
        const val LIFETIME_MS = 120_000L
        const val MAX_BODY = 256
        const val MAX_HEAD = 4096
        const val MAX_FAILURES = 10

        fun newKey() = ByteArray(16).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }

        private fun hostName(host: String) =
            if (host.startsWith('[')) host.substringBefore(']').drop(1) else host.substringBefore(':')

        private val ipv4 = Regex("((25[0-5]|2[0-4]\\d|1?\\d?\\d)\\.){3}(25[0-5]|2[0-4]\\d|1?\\d?\\d)")
        private val ipv6 = Regex("[0-9a-fA-F]{0,4}(:[0-9a-fA-F]{0,4}){2,7}")

        /** Literal IP addresses only, so nothing here ever triggers a name lookup. */
        fun isAddress(value: String) = ipv4.matches(value) ||
            (value.length <= 39 && ipv6.matches(value) && runCatching { InetAddress.getByName(value) }.isSuccess)

        fun local(address: InetAddress) = address.isLoopbackAddress || address.isSiteLocalAddress ||
            address.isLinkLocalAddress || (address.address.size == 16 && address.address[0].toInt() and 0xfe == 0xfc)

        fun lanAddress(): String? = runCatching {
            NetworkInterface.getNetworkInterfaces().asSequence()
                .filter { it.isUp && !it.isLoopback && !it.name.startsWith("tun") }
                .flatMap { it.inetAddresses.asSequence() }
                .firstOrNull { it is Inet4Address && it.isSiteLocalAddress }?.hostAddress
        }.getOrNull()

        private fun digest(value: String) = "'sha256-" + Base64.getEncoder()
            .encodeToString(MessageDigest.getInstance("SHA-256").digest(value.toByteArray())) + "'"

        private const val STYLE = """
:root{--bg:#f4f6fa;--card:#fff;--text:#171f31;--line:#8791a7;--accent:#1559c0;--on:#fff}
@media(prefers-color-scheme:dark){:root:not([data-theme=light]){--bg:#10131c;--card:#1b2030;--text:#f1f3f9;--line:#8791a7;--accent:#8ab4ff;--on:#0b1020}}
:root[data-theme=dark]{--bg:#10131c;--card:#1b2030;--text:#f1f3f9;--line:#8791a7;--accent:#8ab4ff;--on:#0b1020}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:18px system-ui,sans-serif}
main{max-width:28rem;margin:0 auto;padding:1.25rem}
input,button,select{font:inherit;width:100%;min-height:3rem;border-radius:.75rem;border:1px solid var(--line);padding:0 .75rem;background:var(--card);color:var(--text)}
button{background:var(--accent);color:var(--on);border:0;margin-top:.75rem;font-weight:600}
label{display:block;margin:1rem 0 .35rem}
"""
        private const val SCRIPT = """
var theme=document.getElementById('theme');
function paint(v){if(v)document.documentElement.setAttribute('data-theme',v);else document.documentElement.removeAttribute('data-theme')}
try{theme.value=localStorage.getItem('theme')||''}catch(e){}
paint(theme.value);
theme.onchange=function(){paint(theme.value);try{localStorage.setItem('theme',theme.value)}catch(e){}};
document.getElementById('form').onsubmit=function(e){
e.preventDefault();
var out=document.getElementById('out');
out.textContent='Enviando…';
fetch('/send',{method:'POST',headers:{'Content-Type':'text/plain'},body:location.hash.slice(1)+'\n'+document.getElementById('address').value.trim()})
.then(function(r){return r.text()}).then(function(t){out.textContent=t})
.catch(function(){out.textContent='A TV não respondeu. Confira o Wi-Fi e gere um novo código.'});
};
"""
        val PAGE = "<!doctype html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\">" +
            "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Stream na TV</title>" +
            "<link rel=\"icon\" href=\"data:,\"><style>$STYLE</style></head><body><main>" +
            "<h1>Adicionar computador</h1><p>Este endereço aparece na TV. A autorização continua sendo feita no computador.</p>" +
            "<form id=\"form\"><label for=\"address\">Endereço IP do computador</label>" +
            "<input id=\"address\" required maxlength=\"39\" autocomplete=\"off\" autocapitalize=\"off\" placeholder=\"192.168.1.10\">" +
            "<button>Enviar para a TV</button></form><p id=\"out\" role=\"status\"></p>" +
            "<label for=\"theme\">Tema</label><select id=\"theme\"><option value=\"\">Sistema</option>" +
            "<option value=\"light\">Claro</option><option value=\"dark\">Escuro</option></select>" +
            "</main><script>$SCRIPT</script></body></html>"
        val POLICY = "default-src 'none'; script-src ${digest(SCRIPT)}; style-src ${digest(STYLE)}; " +
            "connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    }
}

/** The smallest HTTP server the page needs. */
internal class InviteServer(private val invite: AddressInvite, private val lifetimeMs: Long = AddressInvite.LIFETIME_MS) : AutoCloseable {
    private val server = ServerSocket(0)
    private val slots = Semaphore(4)
    @Volatile private var closed = false
    val port get() = server.localPort

    init {
        val deadline = System.currentTimeMillis() + lifetimeMs
        server.soTimeout = 500
        Thread({
            while (!closed && System.currentTimeMillis() < deadline) {
                val socket = runCatching { server.accept() }.getOrNull() ?: continue
                if (!AddressInvite.local(socket.inetAddress) || !slots.tryAcquire()) {
                    runCatching { socket.close() }
                    continue
                }
                Thread({
                    try { runCatching { socket.use(::serve) } } finally { slots.release() }
                }, "stream-invite-client").start()
            }
            close()
        }, "stream-invite").start()
    }

    private fun serve(socket: Socket) {
        socket.soTimeout = 2000
        val deadline = System.nanoTime() + 5_000_000_000L
        val input = socket.getInputStream()
        fun respond(reply: Reply) {
            val body = reply.body.toByteArray()
            val head = "HTTP/1.1 ${reply.status} -\r\nContent-Type: ${reply.type}\r\nContent-Length: ${body.size}\r\n" +
                "Content-Security-Policy: ${AddressInvite.POLICY}\r\nX-Content-Type-Options: nosniff\r\n" +
                "Referrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
            socket.getOutputStream().apply {
                write(head.toByteArray())
                write(body)
                flush()
            }
            // Drain what was not read, or closing resets the connection before the reply arrives.
            socket.shutdownOutput()
            socket.soTimeout = 200
            var left = 65536
            val sink = ByteArray(1024)
            while (left > 0 && System.nanoTime() < deadline) {
                val n = input.read(sink)
                if (n < 0) break
                left -= n
            }
        }
        val head = readHead(input, deadline) ?: return respond(Reply(431, "Pedido grande demais."))
        val lines = head.split("\r\n")
        val first = lines[0].split(' ')
        if (first.size != 3) return respond(Reply(400, "Pedido inválido."))
        val headers = lines.drop(1).mapNotNull {
            val at = it.indexOf(':')
            if (at <= 0) null else it.substring(0, at).trim().lowercase() to it.substring(at + 1).trim()
        }.toMap()
        val length = headers["content-length"]?.toIntOrNull() ?: 0
        if (length < 0 || length > AddressInvite.MAX_BODY) return respond(Reply(413, "Conteúdo grande demais."))
        val body = ByteArray(length)
        var read = 0
        while (read < length) {
            val n = input.read(body, read, length - read)
            if (n < 0 || System.nanoTime() > deadline) return
            read += n
        }
        respond(invite.respond(first[0], first[1], headers["host"], headers["origin"], body))
    }

    private fun readHead(input: InputStream, deadline: Long): String? {
        val head = StringBuilder()
        while (head.length < AddressInvite.MAX_HEAD && System.nanoTime() < deadline) {
            val next = input.read()
            if (next < 0) return null
            head.append(next.toChar())
            if (next == '\n'.code && head.endsWith("\r\n\r\n")) return head.substring(0, head.length - 4)
        }
        return null
    }

    override fun close() {
        closed = true
        runCatching { server.close() }
    }
}
