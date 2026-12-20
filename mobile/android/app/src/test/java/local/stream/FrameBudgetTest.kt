package local.stream

import org.junit.Assert.*
import org.junit.Test

class FrameBudgetTest {
    @Test fun onlyPowerAndHeatLimitRendering() {
        for (level in -1..6) for (economy in listOf(false,true)) for (saver in listOf(false,true)) {
            val cap = FrameBudget.limit(economy,saver,level)
            if (level>=4) assertEquals(15,cap)
            else if (level>=3 || saver || economy) assertEquals(30,cap)
            else assertEquals(0,cap)
        }
    }
    @Test fun steadyRateAndNoBacklogAfterDelay() {
        val budget = FrameBudget()
        assertEquals(300,(0L until 600L).count { budget.present(30,it*1_000_000_000L/60) })
        assertTrue(budget.present(30,30_000_000_000L))
        assertFalse(budget.present(30,30_001_000_000L))
        assertTrue(budget.present(15,30_002_000_000L))
        assertFalse(budget.present(15,30_050_000_000L))
        assertTrue(budget.present(0,30_051_000_000L))
    }
    @Test fun inputBelowCapIsPreserved() {
        val budget = FrameBudget()
        for (frame in 0L..200L) assertTrue(budget.present(30,frame*41_666_666L))
    }
}
