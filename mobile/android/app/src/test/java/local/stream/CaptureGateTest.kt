package local.stream

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.*
import org.junit.Test

class CaptureGateTest {
    @Test fun separateRevocationDoesNotReenableTheOtherSensor() {
        for (first in listOf(CaptureGate.MIC,CaptureGate.CAMERA)) {
            val second = CaptureGate.BOTH xor first
            val calls = mutableListOf<Int>()
            val gate = CaptureGate(10L) { h, mask -> assertEquals(10L,h); calls.add(mask) }
            gate.revoke(first)
            gate.revoke(first)
            gate.submit(first) { fail("Revoked input reached native code") }
            assertFalse(gate.allowed(first))
            assertTrue(gate.allowed(second))
            var sent = false
            gate.submit(second) { sent = true }
            assertTrue(sent)
            gate.revoke(CaptureGate.BOTH)
            assertEquals(listOf(first,second),calls)
            assertFalse(gate.allowed(second))
        }
    }

    @Test fun pauseAndLateCallbacksAfterFree() {
        val calls = mutableListOf<Int>()
        val gate = CaptureGate(7L) { _, mask -> calls.add(mask) }
        gate.revoke(CaptureGate.BOTH)
        gate.revoke(255)
        gate.submit(CaptureGate.MIC) { fail() }
        gate.submit(CaptureGate.CAMERA) { fail() }
        gate.submit(0) { assertEquals(7L,it) }
        gate.close { assertEquals(7L,it); calls.add(-1) }
        gate.close { fail() }
        gate.submit(0) { fail() }
        gate.revoke(CaptureGate.BOTH)
        assertEquals(listOf(3,-1),calls)
    }

    @Test fun releaseCannotOvertakeNativeRevocation() {
        val started = CountDownLatch(1)
        val resume = CountDownLatch(1)
        val released = CountDownLatch(1)
        val order = mutableListOf<String>()
        val gate = CaptureGate(1L) { _, _ ->
            started.countDown()
            resume.await(3,TimeUnit.SECONDS)
            order.add("revoke")
        }
        val revoke = thread { gate.revoke(CaptureGate.BOTH) }
        assertTrue(started.await(3,TimeUnit.SECONDS))
        val close = thread { gate.close { order.add("free"); released.countDown() } }
        try {
            assertFalse(released.await(30,TimeUnit.MILLISECONDS))
        } finally {
            resume.countDown()
        }
        revoke.join(3000)
        close.join(3000)
        assertEquals(listOf("revoke","free"),order)
    }

    @Test(expected = IllegalArgumentException::class)
    fun nullHandleRejected() {
        CaptureGate(0L) { _, _ -> fail() }
    }
}
