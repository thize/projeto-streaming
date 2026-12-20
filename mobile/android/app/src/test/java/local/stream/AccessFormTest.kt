package local.stream

import org.junit.Assert.*
import org.junit.Test

class AccessFormTest {
    @Test fun passwordBoundaries() {
        for (n in listOf(12,128)) {
            val valid = "~".repeat(n)
            assertEquals("pw:$valid",AccessForm.PASSWORD.code(valid))
        }
        for (bad in listOf("", "12345678901", "1234567890á", "test-only-pass ", "test-only-\npass", "a".repeat(129)))
            assertNull(AccessForm.PASSWORD.code(bad))
    }
    @Test fun invitationDoesNotSelectGuestMode() {
        assertEquals("abc.xyz",AccessForm.INVITATION.code(" pairing abc.xyz\n"))

        assertNull(AccessForm.INVITATION.code("pw:test-only-pass"))
        assertNull(AccessForm.INVITATION.code("pairing pw:test-only-pass"))
        assertNull(AccessForm.INVITATION.code("a".repeat(4096)))
    }
    @Test fun onlyApprovalMaySubmitWithoutCredential() {
        for (raw in listOf("", " ", "\t", "pairing ", "  pairing  \n")) {
            assertNull(AccessForm.INVITATION.code(raw))
            assertNull(AccessForm.PASSWORD.code(raw))
            assertEquals("",AccessForm.APPROVAL.code(raw))
        }
    }

    @Test fun approvalNeverReusesHiddenCredential() {
        for (raw in listOf("example.token", "pw:test-only-pass", "test-only-pass"))
            assertEquals("", AccessForm.APPROVAL.code(raw))
    }
}
