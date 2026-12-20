package local.stream

import java.io.File
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class LocalFixturesTest {
    @get:Rule val folder = TemporaryFolder()

    @Test fun extrasAloneCannotStartASession() {
        assertTrue(LOCAL_FIXTURES)
        assertNull(readLocalFixture(folder.root) { error("Read extras without fixture") })
    }

    @Test fun loopbackPreservesDebugOptionsAndConsumesTheFile() {
        val file = File(folder.root, "loopback")
        file.writeText(" sample ")
        val options = mutableSetOf<String>()
        val result = readLocalFixture(folder.root) { options.add(it) }!!
        assertEquals(setOf("unplug","economy","normalDecoder","audioTrack","replaceSurface"), options)
        assertEquals("10.0.2.2", result.host)
        assertEquals("sample", result.token)
        assertFalse(result.exchange || result.library || result.lowLatency || file.exists())
        assertTrue(result.unplug && result.economy && result.audioTrack && result.replaceSurface)
    }

    @Test fun catalogIsOptInAndUsesItsOwnPort() {
        val file = File(folder.root, "catalog-loopback")
        file.writeText("sample")
        val result = readLocalFixture(folder.root) { false }!!
        assertTrue(result.library && !result.exchange && result.lowLatency)
        assertEquals("10.0.2.2:56821", result.host)
        assertFalse(result.unplug || result.economy || result.audioTrack || result.replaceSurface || file.exists())
    }

    @Test fun textOnlyUsesItsOwnPrivateOneShotFile() {
        val file = File(folder.root, "text-loopback")
        file.writeText("sample")
        val result = readLocalFixture(folder.root) { false }!!
        assertTrue(result.exchange && result.lowLatency)
        assertEquals("10.0.2.2:56822",result.host)
        assertFalse(result.library || result.unplug || result.economy || result.audioTrack || result.replaceSurface)
        assertNull(readLocalFixture(folder.root) { true })
    }

    @Test fun ambiguousOrEmptyFixtureNeverStartsPairing() {
        File(folder.root,"loopback").writeText("sample")
        val file = File(folder.root,"text-loopback")
        file.writeText(" ")
        assertNull(readLocalFixture(folder.root) { false })
        assertTrue(File(folder.root,"loopback").delete())
        assertNull(readLocalFixture(folder.root) { false })
    }
}
