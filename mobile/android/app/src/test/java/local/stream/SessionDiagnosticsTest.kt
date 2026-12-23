package local.stream

import org.junit.Assert.*
import org.junit.Test

class SessionDiagnosticsTest {
    @Test fun recordingOffByDefault() {
        val session = SessionDiagnostics(false)
        session.power(0,0,false)
        session.sample(0,0,91,false,80)
        assertNull(session.export())
        assertFalse(session.recording)
        assertTrue(session.report(0,0,0,0).contains("Aguardando vídeo"))
    }

    @Test fun eightHoursAtThirtyFps() {
        val session = SessionDiagnostics(true)
        session.beginRecording()
        for (i in 0..960) {
            val now = 5678L + i * 30000
            session.power(now, 1, false)
            assertTrue(session.sampleDue(now))
            session.sample(now, i*900, 100-i/12, false, 50)
            assertFalse(session.sampleDue(now+29999))
        }
        val rows = session.export()!!.trimEnd().lines()
        assertEquals(962,rows.size)
        assertEquals("platform,profile,elapsed_s,frames,battery_pct,thermal,charging,interruptions,brightness_pct",rows.first())
        assertEquals("android,economy,0.000,0,100,1,0,0,50",rows[1])
        assertEquals("android,economy,28800.000,864000,20,1,0,0,50",rows.last())
        assertEquals(30, session.limit)
        assertTrue(session.report(28805678,864000,0,0).contains("8:00:00"))
    }

    @Test fun missingValuesAndFinalSampleAtSameInstant() {
        val session = SessionDiagnostics(false)
        session.beginRecording()
        session.power(100,-1,false)
        session.sample(100,0,Int.MIN_VALUE,null,null)
        session.sample(12345,44,101,false,300)
        session.sample(12345,45,80,true,null)
        val rows = session.export()!!.trimEnd().lines()
        assertEquals(3,rows.size)
        assertEquals("android,auto,0.000,0,,,,0,",rows[1])
        assertEquals("android,auto,12.245,45,80,,1,0,",rows[2])
    }

    @Test fun pausesExcludedFromActiveFpsAndCountedOnce() {
        val session = SessionDiagnostics(false)
        session.beginRecording()
        session.power(0,2,false)
        session.sample(0,0,95,false,60)
        session.pause(10000,true)
        session.pause(14000,true)
        session.pause(20000,false)
        session.pause(21000,false)
        session.pause(30000,true)
        session.sample(40000,1200,90,true,60)
        val text = session.report(40000,1200,3,2)
        assertTrue(text.contains("ativa 0:00:20"))
        assertTrue(text.contains("%.1f fps".format(60.0)))
        assertTrue(text.contains("recarga detectada"))
        assertTrue(session.export()!!.contains("android,auto,40.000,1200,90,2,1,2,60"))
    }

    @Test fun heatPeakAndProfileIndependentOfSystemThrottle() {
        val session = SessionDiagnostics(false)
        session.power(0,4,false)
        assertEquals(15,session.limit)
        session.power(1000,0,true)
        assertEquals(30,session.limit)
        session.power(2000,0,false)
        assertEquals(0,session.limit)
        val text = session.report(2000,80,30,3)
        assertTrue(text.contains("Automático"))
        assertTrue(text.contains("normal · pico crítico"))
        assertTrue(text.contains("limite 30 · descartes na fila 3"))
    }

    @Test fun artemisOverlayIncludesCodecResolutionFpsDecodeAndHealth() {
        val session = SessionDiagnostics(false)
        session.power(1000, 0, false)
        session.sample(1000, 0, 88, false, 70)
        session.resolution = "1920×1080"
        session.rtt = "11 ms"
        session.bitrate.receive("8200 kbps")
        session.recordDecodeMs(2.4)
        val (h1, first) = session.overlay(1000, "HEVC", 0, 0, 0)
        assertEquals(SessionDiagnostics.Health.GOOD, h1)
        assertTrue(first.contains("HEVC") && first.contains("1920×1080"))
        assertTrue(first.contains("Dec %.1f ms".format(2.4)) && first.contains("11 ms"))

        val (h2, second) = session.overlay(2000, "HEVC", 60, 0, 0)
        assertEquals(SessionDiagnostics.Health.GOOD, h2)
        assertTrue(second.contains("%.1f tela".format(60.0)))
        assertFalse(second.contains("Som"))
        session.sound = "0,12% perdido · 3 fora de hora"
        assertTrue(session.overlay(2100, "HEVC", 66, 0, 0).second.contains("Som     0,12% perdido"))
        assertTrue(session.report(2100, 66, 0, 0).endsWith("Som 0,12% perdido · 3 fora de hora"))

        session.power(3000, 4, false)
        val (h3, third) = session.overlay(3000, "HEVC", 90, 2, 12, waitingDrops = 2, rescuedKeys = 1)
        assertEquals(SessionDiagnostics.Health.BAD, h3)
        assertTrue(third.contains("esp 2 · resg 1"))
    }

    @Test fun decodeTimeFollowsEachFramePts() {
        val clock = DecodeClock()
        clock.submit(0, 1_000_000)
        clock.submit(16667, 5_000_000)
        assertEquals(8.0, clock.elapsedMs(0, 9_000_000)!!, 0.001)
        assertEquals(6.0, clock.elapsedMs(16667, 11_000_000)!!, 0.001)
        assertNull(clock.elapsedMs(33334, 12_000_000))
        repeat(64) { clock.submit(33334L + it, 0) }
        assertNull(clock.elapsedMs(16667, 12_000_000))
    }
}
