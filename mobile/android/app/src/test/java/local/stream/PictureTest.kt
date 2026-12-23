package local.stream

import org.junit.Assert.assertEquals
import org.junit.Test

class PictureTest {
    @Test fun choicesBecomeTheProfile() {
        assertEquals(Picture.Request(1920, 1080, 60, 0), Picture().request(false, 60))
        assertEquals(Picture.Request(0, 0, 30, 40_000), Picture(Picture.COMPUTER, 30, 40).request(false, 60))
        assertEquals(Picture.Request(1280, 720, 120, 5_000), Picture(Picture.HD, 120, 5).request(false, 120))
        assertEquals(60, Picture(fps = 120).request(false, 90).fps)
        assertEquals(30, Picture(fps = 120).request(true, 120).fps)
        assertEquals(Picture().request(false, 60), Picture("?", 7, -1).request(false, 60))
    }

    @Test fun missingOrWrongSettingsFallBackToTheDefaults() {
        assertEquals(Picture(), Picture.fromSettings(emptyMap<String, Any>()))
        assertEquals(Picture(), Picture.fromSettings(mapOf("videoResolution" to 1, "videoFps" to "30")))
        assertEquals(
            Picture(Picture.HD, 30, 20),
            Picture.fromSettings(mapOf("videoResolution" to "hd", "videoFps" to 30, "videoMbps" to 20))
        )
    }
}
