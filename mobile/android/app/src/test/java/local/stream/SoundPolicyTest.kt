package local.stream

import org.junit.Assert.*
import org.junit.Test

class SoundPolicyTest {
    @Test fun transientLossRespectsPause() {
        val policy = SoundPolicy()
        assertFalse(policy.audible)
        policy.focus(true)
        assertTrue(policy.audible)
        policy.focus(false)
        assertFalse(policy.audible)
        policy.pause(true)
        policy.focus(true)
        assertFalse(policy.audible)
        policy.pause(false)
        assertTrue(policy.audible)
    }

    @Test fun unplugWhilePausedNeedsManualRetry() {
        val policy = SoundPolicy()
        policy.focus(true)
        policy.pause(true)
        policy.unplug()
        policy.retry(true)
        policy.pause(false)
        policy.focus(true)
        assertFalse(policy.audible)
        policy.retry(false)
        assertFalse(policy.audible)
        policy.retry(true)
        assertTrue(policy.audible)
    }

    @Test fun permanentLossDoesNotResumeOnGain() {
        val policy = SoundPolicy()
        policy.focus(true)
        policy.focus(false,true)
        policy.focus(true)
        assertTrue(policy.manual)
        assertFalse(policy.audible)
        policy.retry(true)
        assertTrue(policy.audible)
    }
}
