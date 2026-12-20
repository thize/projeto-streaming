package local.stream

import org.junit.Assert.*
import org.junit.Test

class PlaybackPreferencesTest {
    @Test fun matchesIosVectors() {
        for (sound in listOf(true,false)) for (direct in listOf(true,false)) {
            for (order in listOf("0123456","6543210","4103256")) {
                val value = PlaybackPreferences(sound,direct,order)
                assertEquals(value, PlaybackPreferences.parse(value.code))
            }
        }
        assertEquals(PlaybackPreferences(false,true,"4103256"), PlaybackPreferences.parse("STREAM1-01-4103256"))
    }

    @Test fun rejectsMalformedOrExtendedCodes() {
        for (bad in listOf("", "STREAM1-01-0000000", "STREAM1-02-0123456", "STREAM1-10-012345X",
            "STREAM1-11-0123456-access", "STREAM2-11-0123456", "STREAM1-11-012345",
            "STREAM1-11-0123457", "STREAM1-11-0123456\ncamera=true", "STREAM1-1-0123456")) {
            assertNull(bad,PlaybackPreferences.parse(bad))
        }
    }

    @Test fun exportsOnlyGlobalPlaybackSettings() {
        val settings = mapOf("sound" to false, "direct" to true, "order" to "6543210",
            "token" to "secret", "privateKey" to "fixture", "camera" to true, "microphone" to true,
            "library" to true, "exchange" to true, "favorite" to "pc", "direct/pc" to false)
        assertEquals("STREAM1-01-6543210", PlaybackPreferences.fromSettings(settings).code)
    }

    @Test fun malformedStorageFallsBackPerField() {
        val settings = mapOf("sound" to false, "direct" to 1, "order" to "0000000")
        assertEquals("STREAM1-01-0123456", PlaybackPreferences.fromSettings(settings).code)
    }

    @Test fun profileOverridesNeverCarryOverToAnotherComputer() {
        val imported = PlaybackPreferences.parse("STREAM1-10-6543210")!!
        assertEquals(false to true, imported.forComputer(ComputerProfile("a",sound=false,direct=true)))
        assertEquals(true to false, imported.forComputer(ComputerProfile("b")))
        assertEquals("STREAM1-10-6543210", imported.code)
    }
}
