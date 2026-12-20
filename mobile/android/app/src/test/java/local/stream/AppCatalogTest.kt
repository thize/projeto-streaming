package local.stream

import org.junit.Assert.*
import org.junit.Test

class AppCatalogTest {
    private val apps = AppCatalog().apply { receive("""["Editor","Jogo","Notas"]""") }
    private fun state(result: String = "state", index: Int = -1, owned: String = "[1]") =
        """{"v":1,"running":[0,1],"owned":$owned,"result":"$result","index":$index}"""

    @Test fun legacyOnlyOpens() {
        assertFalse(apps.modern)
        assertNull(apps.request(0,true) { error("Unexpected close") })
        var sent = false
        apps.request(1,false) { sent = true; true }
        assertTrue(sent)
        assertNull(apps.pending)
        assertTrue(apps.message.contains("Confira"))
    }

    @Test fun closeRequiresCurrentOwnership() {
        assertTrue(apps.receive(state()))
        assertEquals(setOf(0,1),apps.running)
        apps.request(0,true) { error("Not owned") }
        apps.request(3,false) { error("Invalid index") }
        assertTrue(apps.receive(state(owned="[]")))
        apps.request(1,true) { error("Stale ownership") }
    }

    @Test fun pendingSurvivesSnapshotsAndClosingUntilTerminalResult() {
        apps.receive(state())
        val request = apps.request(1,true) { true }!!
        apps.request(0,false) { error("Duplicate") }
        for (value in listOf(state(),state("denied",0),state("closing",1))) {
            assertTrue(apps.receive(value))
            assertSame(request,apps.pending)
        }
        assertTrue(apps.receive(state("closed",1,"[]").replace("[0,1]","[0]")))
        assertNull(apps.pending)
        assertTrue(apps.message.contains("fechado"))
        assertTrue(apps.owned.isEmpty())
    }

    @Test fun failedSendTimeoutAndLateTimer() {
        apps.receive(state())
        assertNull(apps.request(1,false) { false })
        assertTrue(apps.message.contains("enviar"))
        val first = apps.request(2,false) { true }!!
        apps.timeout(first)
        assertTrue(apps.message.contains("tempo"))
        val second = apps.request(0,false) { true }
        apps.timeout(first)
        assertSame(second,apps.pending)
    }

    @Test fun malformedStateCannotEnableClose() {
        for (value in listOf(state(owned="[2]"),state(owned="[-1]"),state(owned="[24]"),
                state(owned="[1,1]"),state(owned="[1.0]"),state(owned="""["1"]"""),
                state("unknown",1),state("opened",3),state("state",1),
                state().replace("\"v\":1","\"v\":2"),state()+"x","[1]","[")) {
            apps.receive(state())
            assertFalse(value,apps.receive(value))
            assertTrue(apps.owned.isEmpty())
        }
    }

    @Test fun feedbackAndCatalogReplacement() {
        for (result in listOf("opened","resumed","denied","failed","closed","busy","unavailable")) {
            apps.receive(state())
            apps.request(1,false) { true }
            assertTrue(apps.receive(state(result,1)))
            assertNull(apps.pending)
            assertTrue(apps.message.startsWith("Jogo · "))
        }
        apps.request(1,true) { true }
        assertTrue(apps.receive("""["Outro"]"""))
        assertTrue(apps.owned.isEmpty())
        assertNull(apps.pending)
        assertFalse(apps.modern)
        assertTrue(apps.message.isEmpty())
    }
}
