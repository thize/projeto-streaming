package local.stream

import org.junit.Assert.*
import org.junit.Test

class CatalogAccessTest {
    @Test fun requiresConsentOnBothSides() {
        val off = CatalogAccess(false)
        off.permission(true)
        assertFalse(off.allowed)
        val on = CatalogAccess(true)
        assertFalse(on.allowed)
        on.permission(true)
        on.connected()
        assertTrue(on.allowed)
    }

    @Test fun unsupportedAndDeniedSessionsIgnoreLateGrants() {
        val unsupported = CatalogAccess(true)
        unsupported.connected()
        unsupported.permission(true)
        assertFalse(unsupported.allowed)
        val revoked = CatalogAccess(true)
        revoked.permission(true)
        revoked.permission(false)
        revoked.permission(true)
        assertFalse(revoked.allowed)
    }
}
