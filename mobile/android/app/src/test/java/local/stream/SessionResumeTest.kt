package local.stream

import org.junit.Assert.*
import org.junit.Test

class SessionResumeTest {
    private val resume = SessionResume()
    private val saved = setOf("pc")

    private fun start(explicit: Boolean = false) {
        resume.begin("pc", explicit)
        resume.connected("pc", saved)
    }

    @Test fun backgroundThenDismiss() {
        start()
        resume.interrupted(saved)
        assertEquals("pc", resume.offered(saved))
        resume.clear()
        assertNull(resume.offered(saved))
    }

    @Test fun invitationOrGuestEvenAtSavedAddress() {
        start(explicit = true)
        resume.interrupted(saved)
        assertNull(resume.offered(saved))
    }

    @Test fun requiresConnectedEventAndMatchingRecord() {
        resume.begin("pc", false)
        resume.interrupted(saved)
        assertNull(resume.offered(saved))
        resume.begin("pc", false)
        resume.connected("pc", emptySet())
        resume.interrupted(saved)
        assertNull(resume.offered(saved))
        resume.begin("other", false)
        resume.connected("pc", saved)
        resume.interrupted(saved)
        assertNull(resume.offered(saved))
    }

    @Test fun explicitExitAndNormalCompletion() {
        start()
        assertNull(resume.offered(saved))
        resume.clear()
        resume.interrupted(saved)
        assertNull(resume.offered(saved))
    }

    @Test fun revokedOrAmbiguousFailuresStayClosed() {
        start()
        resume.ended()
        resume.interrupted(saved)
        assertNull(resume.offered(saved))
    }

    @Test fun timeoutThenForgetOrReconnect() {
        start()
        resume.interrupted(saved)
        resume.ended()
        assertEquals("pc",resume.offered(saved))
        assertNull(resume.offered(emptySet()))
        assertNull(resume.offered(saved))
        start()
        resume.interrupted(saved)
        resume.begin("pc",false)
        assertNull(resume.offered(saved))
    }

    @Test fun disappearingRecordCannotStartPairing() {
        start()
        resume.interrupted(saved)
        assertEquals("pc", resume.offered(saved))
        val result = runCatching { sessionCredential("", requireSaved = true) { "" } }
        assertTrue(result.exceptionOrNull() is IllegalStateException)
        assertEquals("stored", sessionCredential("", true) { "stored" })
        assertEquals("", sessionCredential("", false) { "" })
        assertEquals("invite", sessionCredential("invite", false) { error("Unexpected vault read") })
    }
}
