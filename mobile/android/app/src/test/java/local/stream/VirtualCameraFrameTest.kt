package local.stream

import org.junit.Assert.*
import org.junit.Test

class VirtualCameraFrameTest {
    private fun fakeJpeg(size: Int, soi: Boolean = true): ByteArray {
        val out = ByteArray(size)
        if (soi && size >= 2) {
            out[0] = 0xFF.toByte()
            out[1] = 0xD8.toByte()
        }
        return out
    }

    @Test fun validatesJpegBoundsAndSoiHeader() {
        assertFalse(VirtualCameraFrame.isValidJpeg(byteArrayOf()))
        assertFalse(VirtualCameraFrame.isValidJpeg(fakeJpeg(3)))
        assertFalse(VirtualCameraFrame.isValidJpeg(fakeJpeg(4, soi = false)))
        assertTrue(VirtualCameraFrame.isValidJpeg(fakeJpeg(4)))
        assertTrue(VirtualCameraFrame.isValidJpeg(fakeJpeg(65535)))
        assertFalse(VirtualCameraFrame.isValidJpeg(fakeJpeg(65536)))
    }

    @Test fun selectQualityStepsDownUntilFrameFits() {
        val tried = mutableListOf<Int>()
        val result = VirtualCameraFrame.selectQuality { quality ->
            tried.add(quality)
            when (quality) {
                72 -> fakeJpeg(70000)
                45 -> fakeJpeg(65536)
                20 -> fakeJpeg(12345)
                else -> null
            }
        }
        assertEquals(listOf(72, 45, 20), tried)
        assertNotNull(result)
        assertEquals(12345, result!!.size)
    }

    @Test fun selectQualityReturnsFirstValidOrNullWhenAllFail() {
        val tried = mutableListOf<Int>()
        val first = VirtualCameraFrame.selectQuality { quality ->
            tried.add(quality)
            fakeJpeg(4000)
        }
        assertEquals(listOf(72), tried)
        assertEquals(4000, first!!.size)

        val none = VirtualCameraFrame.selectQuality { fakeJpeg(70000) }
        assertNull(none)

        val badHeader = VirtualCameraFrame.selectQuality { fakeJpeg(500, soi = false) }
        assertNull(badHeader)
    }

    @Test fun gateEnforcesConsentRevocationAndMonotonicInterval() {
        val denied = VirtualCameraGate(initialAllowed = false)
        assertFalse(denied.isAllowed())
        assertFalse(denied.shouldSend(0L))

        val gate = VirtualCameraGate(initialAllowed = true, minIntervalMs = 100L)
        assertTrue(gate.shouldSend(0L))
        assertFalse(gate.shouldSend(50L))
        assertFalse(gate.shouldSend(99L))
        assertTrue(gate.shouldSend(100L))
        assertFalse(gate.shouldSend(90L)) // backwards timestamp rejected
        assertTrue(gate.shouldSend(250L))

        gate.revoke()
        assertFalse(gate.isAllowed())
        assertFalse(gate.shouldSend(1000L))
    }
}
