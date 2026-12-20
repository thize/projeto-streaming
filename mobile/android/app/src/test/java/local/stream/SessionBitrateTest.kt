package local.stream

import org.junit.Assert.*
import org.junit.Test

class SessionBitrateTest {
    @Test fun oldHostOnlyShowsObservedTraffic() {
        val rate = SessionBitrate()
        assertEquals("",rate.summary())
        assertEquals("",rate.details())
        rate.receive("7345 kbps")
        assertEquals(" · 7345 kbps recebidos",rate.summary())
        rate.receive("0 kbps")
        assertEquals("\nTaxa recebida · 0 kbps",rate.details())
        assertFalse(rate.summary().contains("meta"))
    }

    @Test fun targetCanPrecedeAnySampleAndNeverImpersonatesThroughput() {
        val rate = SessionBitrate()
        rate.announce("100000 initial")
        assertEquals(" · meta 100000 kbps",rate.summary())
        assertTrue(rate.details().contains("Meta inicial do computador"))
        rate.receive("120300 kbps")
        rate.announce("500 congestion")
        assertEquals(" · 120300 kbps recebidos · meta 500 kbps",rate.summary())
        assertTrue(rate.details().contains("Redução por perdas ou fila persistente"))
        rate.receive("1024 kbps")
        assertTrue(rate.details().contains("meta",ignoreCase=true))
        assertFalse(rate.details().contains("estáveis"))
        rate.announce("750 stable")
        assertTrue(rate.details().contains("Aumento após seis amostras estáveis"))
        assertFalse(rate.details().contains("Redução"))
    }

    @Test fun malformedEventsCannotOverwriteOrInjectLabels() {
        val rate = SessionBitrate()
        rate.receive("3000 kbps")
        rate.announce("4000 initial")
        val before = rate.details()
        for (input in listOf("499 congestion","100001 stable","-500 initial","500.0 initial","500 unknown",
            "500 STABLE","500  stable","500 stable\n","500 stable\u0000","٥٠٠ initial","500 stable extra","", "9".repeat(4096))) {
            rate.announce(input)
            rate.receive(input)
            assertEquals(before,rate.details())
        }
        for (input in listOf("9999999999 kbps","-1 kbps","500 kbps\n","500 kbps · meta 800 kbps")) {
            rate.receive(input)
            assertEquals(before,rate.details())
        }
    }

    @Test fun adaptiveRateDoesNotChangePlaybackProfileOrDiagnosticExport() {
        for (economy in listOf(true,false)) {
            val session = SessionDiagnostics(economy)
            val next = SessionDiagnostics(economy)
            for (diagnostic in listOf(session,next)) {
                diagnostic.beginRecording()
                diagnostic.power(0,0,false)
                diagnostic.sample(0,0,90,false,50)
            }
            session.bitrate.receive("7000 kbps")
            session.bitrate.announce("8000 initial")
            session.bitrate.announce("6400 congestion")
            session.bitrate.announce("7200 stable")
            assertTrue(session.report(1000,30,0,0).contains("Meta desta sessão · 7200 kbps"))
            assertFalse(next.report(1000,30,0,0).contains("kbps"))
            assertEquals(if (economy) 30 else 0,session.limit)
            assertEquals(next.limit,session.limit)
            assertEquals(next.export(),session.export())
        }
    }
}
