package local.stream.tv

import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.Socket
import java.net.URI
import org.junit.Assert.*
import org.junit.Test

class AddressInviteTest {
    private var now = 0L
    private val received = mutableListOf<String>()
    private val invite = AddressInvite("k".repeat(32), expiresAt = 1000, clock = { now },
        hosts = { setOf("192.168.1.5", "127.0.0.1") }, accept = { received.add(it) })

    private fun send(body: String, host: String = "192.168.1.5:4000", origin: String? = null) =
        invite.respond("POST", "/send", host, origin, body.toByteArray()).status

    private val good = "${"k".repeat(32)}\n192.168.1.10"

    @Test fun servesThePageWithoutRevealingTheKey() {
        val reply = invite.respond("GET", "/", "192.168.1.5:4000", null, ByteArray(0))
        assertEquals(200, reply.status)
        assertFalse(reply.body.contains(invite.key))
        assertFalse(Regex("(src|href)=\"http").containsMatchIn(reply.body))
        assertTrue(reply.body.contains("data-theme") && reply.body.contains("prefers-color-scheme"))
        assertTrue(AddressInvite.POLICY.contains("default-src 'none'"))
    }

    @Test fun wrongKeyIsRefusedAndGuessingIsLimited() {
        assertEquals(403, send("${"x".repeat(32)}\n192.168.1.10"))
        assertEquals(403, send("192.168.1.10"))
        repeat(AddressInvite.MAX_FAILURES - 2) { send("bad\n1.2.3.4") }
        assertEquals(410, send(good))
        assertTrue(received.isEmpty())
    }

    @Test fun worksOnlyOnce() {
        assertEquals(200, send(good, origin = "http://192.168.1.5:4000"))
        assertEquals(410, send(good))
        assertEquals(listOf("192.168.1.10"), received)
    }

    @Test fun expires() {
        now = 1000
        assertEquals(410, send(good))
        assertTrue(received.isEmpty())
    }

    @Test fun refusesLargeBodyForeignHostsAndNonAddresses() {
        assertEquals(413, send(good + " ".repeat(AddressInvite.MAX_BODY)))
        assertEquals(403, send(good, host = "evil.example:4000"))
        assertEquals(403, send(good, origin = "http://evil.example"))
        for (value in listOf("example.com", "999.1.1.1", "192.168.1.10/x", "", ":::::::::")) assertEquals(value, 400,
            send("${"k".repeat(32)}\n$value"))
        assertEquals(200, send("${"k".repeat(32)}\nfd12::10"))
    }

    @Test fun onlyLocalPeers() {
        for (ip in listOf("127.0.0.1", "10.0.0.2", "192.168.0.9", "172.16.1.1", "169.254.1.1", "fd12::1", "fe80::1"))
            assertTrue(ip, AddressInvite.local(InetAddress.getByName(ip)))
        for (ip in listOf("8.8.8.8", "100.64.0.1", "2001:4860::1"))
            assertFalse(ip, AddressInvite.local(InetAddress.getByName(ip)))
    }

    @Test fun serverAnswersOverASocketAndStops() {
        val live = AddressInvite("key", System.currentTimeMillis() + 10_000, hosts = { setOf("127.0.0.1") },
            accept = { received.add(it) })
        InviteServer(live, 10_000).use { server ->
            fun post(body: String): Int {
                val connection = URI("http://127.0.0.1:${server.port}/send").toURL().openConnection() as HttpURLConnection
                connection.doOutput = true
                connection.outputStream.use { it.write(body.toByteArray()) }
                assertNull(connection.getHeaderField("Access-Control-Allow-Origin"))
                assertNotNull(connection.getHeaderField("Content-Security-Policy"))
                return connection.responseCode
            }
            assertEquals(413, post("x".repeat(10_000)))
            Socket("127.0.0.1", server.port).use { socket ->
                socket.getOutputStream().write(("GET / HTTP/1.1\r\nX: " + "a".repeat(8000)).toByteArray())
                assertTrue(socket.getInputStream().bufferedReader().readLine().contains("431"))
            }
            assertEquals(403, post("nope\n10.0.0.1"))
            assertEquals(200, post("key\n10.0.0.1"))
            assertEquals(410, post("key\n10.0.0.1"))
        }
        assertEquals(listOf("10.0.0.1"), received)
    }
}
