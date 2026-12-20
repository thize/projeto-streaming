package local.stream

import org.junit.Assert.*
import org.junit.Test

class PermissionRequestTest {
    @Test fun onlyMatchingSystemResultCanEnableOneSensorOnce() {
        val request = PermissionRequest()
        assertFalse(request.consume("camera"))
        assertTrue(request.begin("mic"))
        assertFalse(request.consume("camera"))
        assertTrue(request.consume("mic"))
        assertFalse(request.consume("mic"))
    }

    @Test fun differentAccessInvalidatesEvenAfterReturningHome() {
        val request = PermissionRequest()
        assertTrue(request.begin("camera"))
        request.supersede()
        assertFalse(request.begin("camera"))
        assertFalse(request.begin("mic"))
        assertFalse(request.consume("camera"))
        assertTrue(request.begin("camera"))
        assertTrue(request.consume("camera"))
    }
}
