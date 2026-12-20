package local.stream

import org.junit.Assert.*
import org.junit.Test

class PcmQueueTest {
    private val queue = PcmQueue().apply { allow(true) }
    private val packet = ByteArray(240*4)

    @Test fun partialWritesContinueAtExactStereoFrame() {
        val offsets = mutableListOf<Int>()
        val counts = listOf(120,0,60,60).iterator()
        var time = 0L
        val frames = writePcm(240,{ true },{ time },{ time += it }) { offset, timeout ->
            assertTrue(timeout in 1L..5_000_000L)
            offsets.add(offset)
            time += 1_000_000L
            counts.next()
        }
        assertEquals(listOf(0,120,120,180), offsets)
        assertEquals(240,frames)
        assertEquals(5_000_000L,time)
    }

    @Test fun pauseResumeDuringNativeWriteCannotReplayTail() {
        val epoch = queue.generation
        assertTrue(queue.submit(epoch,packet))
        var writes = 0
        val frames = writePcm(240,{ queue.active(epoch) },{ 0L }) { _,_ ->
            writes++
            queue.allow(false)
            queue.allow(true)
            120
        }
        assertEquals(120,frames)
        assertEquals(1,writes)
        assertNull(queue.poll(0))
        assertFalse(queue.submit(epoch,packet))
        assertTrue(queue.submit(queue.generation,packet))
        assertSame(packet,queue.poll(0)?.bytes)
    }

    @Test fun cancelDuringBackpressureStopsRetryAndDraining() {
        val epoch = queue.generation
        assertTrue(queue.submit(epoch,packet))
        queue.finish(drain=true)
        assertTrue(queue.running())
        assertFalse(queue.submit(epoch,packet))
        var writes = 0
        val frames = writePcm(240,{ queue.active(epoch) },{ 0L },{ queue.finish(false) }) { _,_ ->
            writes++
            0
        }
        assertEquals(0,frames)
        assertEquals(1,writes)
        assertFalse(queue.running())
        queue.allow(true)
        assertFalse(queue.active(queue.generation))
        assertFalse(queue.submit(queue.generation,packet))
    }

    @Test fun deadlineIsSharedAcrossAllRetries() {
        var time = 0L
        val timeouts = mutableListOf<Long>()
        val frames = writePcm(240,{ true },{ time },{ time += it }) { _,timeout ->
            timeouts.add(timeout)
            time += timeout
            0
        }
        assertEquals(listOf(5_000_000L,5_000_000L,5_000_000L,2_000_000L),timeouts)
        assertEquals(20_000_000L,time)
        assertEquals(0,frames)
    }

    @Test fun nonAdvancingClockAndFatalOutputAreBounded() {
        var writes = 0
        assertEquals(0,writePcm(240,{ true },{ 0L },{}) { _,_ -> writes++; 0 })
        assertEquals(16,writes)
        assertEquals(80,writePcm(240,{ true },{ 0L }) { offset,_ -> if(offset == 0) 80 else -1 })
        assertEquals(0,writePcm(240,{ false },{ 0L }) { _,_ -> error("stale generation") })
    }

    @Test fun saturatedQueueRetainsOnlyLatestSixteenPackets() {
        val packets = List(19) { packet.copyOf() }
        packets.forEach { assertTrue(queue.submit(queue.generation,it)) }
        assertEquals(720L,queue.dropped)
        queue.finish(drain=true)
        packets.drop(3).forEach { assertSame(it,queue.poll(0)?.bytes) }
        assertFalse(queue.running())
    }

    @Test fun initialAndSteadyDropsAccountForEveryFrame() {
        var ms = 0L
        val q = PcmQueue { ms*1_000_000L }
        ms = 2
        q.allow(true)
        repeat(18) { q.submit(q.generation,packet) }
        ms = 8
        q.opened()
        ms = 11
        q.accepted()
        ms = 17
        q.allow(false)
        q.allow(true)
        q.opened()
        repeat(17) { q.submit(q.generation,packet) }
        q.accepted()
        assertEquals("focusMs=2 openedMs=8 firstWriteMs=11 dropsBeforeWrite=480 dropsAfterWrite=240",q.metrics())
        assertEquals(720L,q.dropped)
    }

    @Test fun concurrentPollAndOverflowPreserveOrderAndAccounting() {
        val received = mutableListOf<Int>()
        val reader = kotlin.concurrent.thread(isDaemon=true) {
            while (queue.running()) queue.poll(100)?.let {
                received.add(java.nio.ByteBuffer.wrap(it.bytes).int)
            }
        }
        repeat(20000) { index ->
            assertTrue(queue.submit(queue.generation,java.nio.ByteBuffer.allocate(4).putInt(index).array()))
        }
        queue.finish(true)
        reader.join(5000)
        assertFalse(reader.isAlive)
        assertEquals(20000L,received.size+queue.dropped)
        assertTrue(received.zipWithNext().all { (a,b) -> a < b })
        assertEquals(19999,received.last())
    }

    @Test fun cancellationWakesWaitingConsumer() {
        val reader = java.util.concurrent.FutureTask { queue.poll(30000) }
        kotlin.concurrent.thread(isDaemon=true) { reader.run() }
        queue.finish(false)
        assertNull(reader.get(2,java.util.concurrent.TimeUnit.SECONDS))
    }
}
