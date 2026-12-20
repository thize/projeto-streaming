package local.stream

import org.junit.Assert.*
import org.junit.Test

class NextAccessTest {
    private val access = NextAccess()

    @Test fun summaryIsHiddenUntilAnAccessIsOn() {
        assertEquals("",access.summary())
        access.library = true
        access.microphone = true
        assertEquals("biblioteca, microfone",access.summary())
        access.camera = true
        access.exchange = true
        assertEquals("biblioteca, troca de texto, prévia da câmera, microfone",access.summary())
        access.clear()
        assertEquals("",access.summary())
    }

    @Test fun disableAllRejectsLateApprovalWithoutClearingNewChoices() {
        access.library = true
        assertTrue(access.request.begin("camera"))
        access.clear()
        access.exchange = true
        assertFalse(access.request.begin("camera"))
        assertFalse(access.request.consume("camera"))
        assertEquals("troca de texto",access.summary())
        assertTrue(access.request.begin("camera"))
        assertTrue(access.request.consume("camera"))
    }

    @Test fun backgroundClearsChoicesButPreservesMatchingPlatformPrompt() {
        access.exchange = true
        assertTrue(access.request.begin("mic"))
        access.clear(keepSystemRequest = true)
        assertEquals("",access.summary())
        assertFalse(access.request.consume("camera"))
        assertTrue(access.request.consume("mic"))
        assertFalse(access.request.consume("mic"))
    }

    @Test fun optionalAccessRequiresOneConfirmationEvenForAnInvitation() {
        assertNull(access.prepare("192.0.2.1","",false))
        access.library = true
        val prompt = checkNotNull(access.prepare("192.0.2.1","example.token",false))
        assertEquals("192.0.2.1",prompt.destination)
        assertEquals("biblioteca",prompt.resources)
        assertEquals("example.token",access.confirm(prompt))
        assertNull(access.confirm(prompt))
        assertEquals("biblioteca",access.summary())
    }

    @Test fun passwordAndResumeClearAllWithoutConfirmation() {
        for (resume in listOf(true,false)) {
            access.camera = true
            access.exchange = true
            assertTrue(access.request.begin("mic"))
            assertNull(access.prepare("192.0.2.1",if (resume) "" else "pw:testonlypass",resume))
            assertFalse(access.request.consume("mic"))
            assertEquals("",access.summary())
        }
    }

    @Test fun cancelAndLateDismissCannotConsumeReplacement() {
        access.microphone = true
        val old = checkNotNull(access.prepare("192.0.2.1","example.token",false))
        access.dismiss(old)
        assertEquals("microfone",access.summary())
        val fresh = checkNotNull(access.prepare("192.0.2.1","",false))
        access.dismiss(old)
        assertNull(access.confirm(old))
        assertEquals("",access.confirm(fresh))
    }

    @Test fun changedSelectionAndBackgroundInvalidateReview() {
        access.library = true
        val first = checkNotNull(access.prepare("192.0.2.1","",false))
        access.exchange = true
        assertNull(access.confirm(first))
        val second = checkNotNull(access.prepare("192.0.2.1","example.token",false))
        access.clear(keepSystemRequest = true)
        access.exchange = true
        access.library = true
        assertNull(access.confirm(second))
    }
}
