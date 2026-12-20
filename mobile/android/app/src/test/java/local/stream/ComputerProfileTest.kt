package local.stream

import org.junit.Assert.*
import org.junit.Test

class ComputerProfileTest {
    @Test fun cleanDisplayName() {
        assertEquals("Sala",ComputerProfile("pc"," \nSa\u202Ela\u2028 ").normalized().title)
        assertEquals("pc",ComputerProfile("pc","\t").normalized().title)
        assertEquals("🌊".repeat(48),ComputerProfile("pc","🌊".repeat(60)).normalized().title)
    }
    @Test fun overrideIndependently() {
        assertEquals(true to false, ComputerProfile("pc").resolve(true,false))
        assertEquals(false to true, ComputerProfile("pc",sound=false).resolve(true,true))
        assertEquals(false to false, ComputerProfile("pc",direct=false).resolve(false,true))
    }
}
