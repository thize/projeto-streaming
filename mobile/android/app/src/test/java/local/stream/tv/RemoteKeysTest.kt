package local.stream.tv

import android.view.KeyEvent
import org.junit.Assert.*
import org.junit.Test

class RemoteKeysTest {
    @Test fun mapsTvAndFireRemoteButtons() {
        assertEquals(RemoteAction.OK, remoteAction(KeyEvent.KEYCODE_DPAD_CENTER))
        for (key in listOf(KeyEvent.KEYCODE_MENU, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE))
            assertEquals(RemoteAction.PANEL, remoteAction(key))
        assertEquals(RemoteAction.BACK, remoteAction(KeyEvent.KEYCODE_BACK))
        assertEquals(RemoteAction.PAGE_UP, remoteAction(KeyEvent.KEYCODE_CHANNEL_UP))
        assertEquals(RemoteAction.PAGE_DOWN, remoteAction(KeyEvent.KEYCODE_CHANNEL_DOWN))
        assertEquals(RemoteAction.FINE_UP, remoteAction(KeyEvent.KEYCODE_MEDIA_REWIND))
        assertEquals(RemoteAction.FINE_DOWN, remoteAction(KeyEvent.KEYCODE_MEDIA_FAST_FORWARD))
        assertTrue(RemoteAction.PAGE_UP.wheel() > RemoteAction.FINE_UP.wheel() && RemoteAction.FINE_UP.wheel() > 0)
        assertTrue(RemoteAction.PAGE_DOWN.wheel() < RemoteAction.FINE_DOWN.wheel() && RemoteAction.FINE_DOWN.wheel() < 0)
        assertEquals(0, RemoteAction.UP.wheel())
        assertNull(remoteAction(KeyEvent.KEYCODE_VOLUME_UP))
        assertNull(remoteAction(KeyEvent.KEYCODE_HOME))
    }

    private val sent = mutableListOf<Int>()
    private val ok = OkButton { sent.add(it) }

    @Test fun pressClicksLeftOnRelease() {
        ok.down(0)
        assertEquals(emptyList<Int>(), sent)
        ok.up(100)
        assertEquals(listOf(1, 0), sent)
    }

    @Test fun longPressClicksRightOnce() {
        ok.down(0)
        ok.hold(OkButton.LONG_MS)
        ok.up(900)
        assertEquals(listOf(2, 0), sent)
    }

    @Test fun twoQuickPressesAreADoubleClick() {
        ok.down(0)
        ok.up(80)
        ok.down(200)
        ok.up(260)
        assertEquals(listOf(1, 0, 1, 0), sent)
    }

    @Test fun secondPressHeldDragsUntilTheNextPress() {
        ok.down(0)
        ok.up(80)
        ok.down(200)
        ok.hold(200 + OkButton.LONG_MS)
        ok.up(900)
        assertTrue(ok.dragging)
        assertEquals(listOf(1, 0, 1), sent)
        ok.down(3000)
        ok.up(3050)
        assertFalse(ok.dragging)
        assertEquals(listOf(1, 0, 1, 0), sent)
    }

    @Test fun cancelReleasesOnlyWhatIsHeld() {
        ok.down(0)
        ok.cancel()
        assertEquals(emptyList<Int>(), sent)
        ok.down(1000)
        ok.up(1050)
        ok.down(1100)
        ok.cancel()
        ok.up(1200)
        assertEquals(listOf(1, 0, 1, 0), sent)
    }
}
