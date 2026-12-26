package local.stream.tv

import local.stream.Picture
import org.junit.Assert.*
import org.junit.Test

class TvPolicyTest {
    @Test fun smallDevicesAreCapped() {
        assertTrue(smallDevice(true, 4L shl 30))
        assertTrue(smallDevice(false, 1_500_000_000))
        assertFalse(smallDevice(false, 3L shl 30))
        val asked = Picture(Picture.COMPUTER, 120, 0)
        assertEquals(Picture(Picture.AUTOMATIC, 60, SMALL_MBPS), tvPicture(asked, true))
        assertEquals(asked, tvPicture(asked, false))
        assertEquals(Picture(Picture.HD, 30, 5), tvPicture(Picture(Picture.HD, 30, 5), true))
    }

    @Test fun picksTheRefreshRateThatMatchesTheSession() {
        fun mode(id: Int, rate: Float, width: Int = 1920) = ScreenMode(id, width, width * 9 / 16, rate)
        val modes = listOf(mode(1, 50f), mode(2, 59.94f), mode(3, 60f), mode(4, 120f), mode(5, 60f, 3840), mode(6, 30f))
        assertEquals(3, preferredMode(modes, modes[0], 60))
        assertEquals(6, preferredMode(modes, modes[0], 30))
        assertEquals(4, preferredMode(modes, modes[0], 120))
        assertEquals(0, preferredMode(listOf(mode(1, 50f)), modes[0], 60))
    }
}
