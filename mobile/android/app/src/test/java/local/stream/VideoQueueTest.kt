package local.stream

import org.junit.Assert.*
import org.junit.Test

class VideoQueueTest {
    private val delta = byteArrayOf(0,0,1,0x41,0)
    private val idr = byteArrayOf(0,0,1,0x65,0)
    private val hevc = byteArrayOf(0,0,1,0x26,1)

    @Test fun eachRunOfDropsAsksForOneKeyframe() {
        val q = VideoQueue()
        q.started = true
        repeat(6) { assertFalse(q.offer(delta,false,it * 30_000_000L)) }
        assertTrue(q.offer(delta,false,280_000_000L))
        assertFalse(q.offer(delta,false,300_000_000L))
        assertFalse(q.offer(idr,false,320_000_000L))
        assertSame(idr,q.next(0))
        repeat(6) { q.offer(delta,false,400_000_000L + it * 30_000_000L) }
        assertTrue(q.offer(delta,false,700_000_000L))
    }

    @Test fun freshBurstIsNotAnOverflow() {
        val q = VideoQueue()
        q.started = true
        val data = List(15) { byteArrayOf(it.toByte()) }
        data.forEachIndexed { index, bytes -> q.offer(bytes,false,index * 1_000_000L) }
        data.forEach { assertSame(it,q.next(0)) }
        assertNull(q.next(0))
        assertEquals(0,q.dropped)
    }

    @Test fun staleBacklogRequiresIndependentFrame() {
        val q = VideoQueue()
        q.started = true
        repeat(6) { q.offer(delta,false,it * 30_000_000L) }
        q.offer(delta,false,280_000_000L)
        assertNull(q.next(0))
        q.offer(delta,false,300_000_000L)
        q.offer(idr,false,320_000_000L)
        assertSame(idr,q.next(0))
        assertEquals(8,q.dropped)
        assertEquals(280L,q.overflowAtMs)
    }

    @Test fun startupIsTimeBounded() {
        val q = VideoQueue()
        repeat(12) { q.offer(delta,true,it * 40_000_000L) }
        assertEquals(0,q.dropped)
        q.offer(hevc,true,600_000_000L)
        assertSame(hevc,q.next(0))
        assertEquals(12,q.dropped)
    }

    @Test fun firstFrameDoesNotDiscardStartupBacklog() {
        val q = VideoQueue()
        repeat(10) { q.offer(delta,true,it * 33_000_000L) }
        q.started = true
        q.offer(delta,true,350_000_000L)
        assertEquals(0,q.dropped)
        repeat(11) { assertSame(delta,q.next(0)) }
        repeat(7) { q.offer(delta,true,360_000_000L+it*45_000_000L) }
        assertEquals(7,q.dropped)
    }

    @Test fun activeDrainGetsOneBoundedStartupExtension() {
        val q = VideoQueue()
        repeat(12) { q.offer(delta,false,200_000_000L + it*25_000_000L) }
        repeat(5) { q.next(0) { 790_000_000L } }
        q.started = true
        q.offer(delta,false,820_000_000L)
        assertEquals(0,q.dropped)
        q.next(0) { 840_000_000L }
        q.offer(idr,false,850_000_000L)
        assertEquals(7,q.dropped)
        assertSame(idr,q.next(0))
    }

    @Test fun activeDrainCannotExtendBeyondNineHundredMs() {
        val q = VideoQueue()
        q.offer(delta,false,0)
        repeat(9) { q.offer(delta,false,500_000_000L + it*10_000_000L) }
        q.next(0) { 596_000_000L }
        q.offer(delta,false,610_000_000L)
        q.next(0) { 895_000_000L }
        q.offer(idr,false,900_000_000L)
        assertEquals(9,q.dropped)
        assertSame(idr,q.next(0))
    }

    @Test fun preserveRecentIdrAndDependents() {
        val q = VideoQueue()
        q.started = true
        repeat(4) { q.offer(delta,false,it * 20_000_000L) }
        q.offer(idr,false,210_000_000L)
        q.offer(delta,false,230_000_000L)
        q.offer(delta,false,255_000_000L)
        assertEquals(4,q.dropped)
        assertSame(idr,q.next(0))
        repeat(2) { assertSame(delta,q.next(0)) }
    }

    @Test fun boundedEvenBeforeDecoderStarts() {
        val q = VideoQueue()
        repeat(36) { q.offer(delta,false,it*16_666_666L) }
        assertEquals(0,q.dropped)
        q.offer(idr,false,599_999_999L)
        assertEquals(36,q.peak)
        assertEquals(36,q.dropped)
        assertSame(idr,q.next(0))
        assertFalse(q.isNotEmpty())
    }

    @Test fun liveBurstStillHasEighteenSlots() {
        val q = VideoQueue()
        q.started = true
        repeat(18) { q.offer(delta,false,it*1_000_000L) }
        q.offer(idr,false,19_000_000L)
        assertEquals(18,q.peak)
        assertEquals(18,q.dropped)
        assertSame(idr,q.next(0))
    }

    @Test fun compressedMemoryIsBoundedAndFreed() {
        val q = VideoQueue()
        val oneMiB = ByteArray(1024*1024)
        repeat(8) { q.offer(oneMiB,false,0) }
        assertSame(oneMiB,q.next(0))
        q.offer(oneMiB,false,0)
        assertEquals(0,q.dropped)
        q.offer(idr,false,1)
        assertEquals(8,q.dropped)
        assertSame(idr,q.next(0))
        repeat(8) { q.offer(oneMiB,false,1) }
        q.clear()
        repeat(8) { q.offer(oneMiB,false,2) }
        assertEquals(8,q.dropped)
    }

    @Test fun retainDecodableSuffixUntilExactLiveDeadline() {
        for (key in listOf(idr,hevc)) {
            val q = VideoQueue().apply { started = true }
            val h265 = key === hevc
            q.offer(delta,h265,0)
            q.offer(key,h265,1_000_000L)
            repeat(4) { q.offer(delta,h265,2_000_000L + it) }
            q.offer(delta,h265,250_000_000L)
            assertEquals(1,q.dropped)
            assertEquals(1,q.rescuedKeys)
            assertEquals(0,q.waitingDrops)
            assertSame(key,q.next(0))
            repeat(5) { assertSame(delta,q.next(0)) }
            assertNull(q.next(0))
        }
    }

    @Test fun expiredKeyAndDependentsStayDiscardedUntilNewKey() {
        val q = VideoQueue().apply { started = true }
        q.offer(delta,false,0)
        q.offer(idr,false,1_000_000L)
        repeat(4) { q.offer(delta,false,2_000_000L + it) }
        q.offer(delta,false,251_000_000L)
        q.offer(delta,false,270_000_000L)
        assertNull(q.next(0))
        q.offer(idr,false,300_000_000L)
        assertSame(idr,q.next(0))
        assertEquals(8,q.dropped)
        assertEquals(2,q.waitingDrops)
        assertEquals(0,q.rescuedKeys)
    }

    @Test fun replaceSmallExpiredBacklogOnlyWithIndependentInput() {
        val q = VideoQueue().apply { started = true }
        q.offer(delta,false,0)
        q.offer(delta,false,250_000_000L)
        assertEquals(0,q.dropped)
        q.offer(idr,false,270_000_000L)
        assertEquals(2,q.dropped)
        assertEquals(0,q.waitingDrops)
        assertSame(idr,q.next(0))
        assertNull(q.next(0))
    }

    @Test fun latestIndependentFrameWinsWithinByteBudget() {
        val q = VideoQueue().apply { started = true }
        val large = ByteArray(4*1024*1024)
        val latest = idr + byteArrayOf(7)
        q.offer(large,false,0)
        q.offer(idr,false,1)
        q.offer(latest,false,2)
        q.offer(delta,false,3)
        q.offer(large,false,4)
        assertEquals(2,q.dropped)
        assertSame(latest,q.next(0))
        assertSame(delta,q.next(0))
        assertSame(large,q.next(0))
    }

    @Test fun neverRetainSuffixOverByteBudget() {
        val q = VideoQueue().apply { started = true }
        val large = ByteArray(4*1024*1024)
        q.offer(idr,false,0)
        q.offer(large,false,1)
        q.offer(large,false,2)
        assertEquals(3,q.dropped)
        assertNull(q.next(0))
        q.offer(idr,false,3)
        assertSame(idr,q.next(0))
    }

    @Test fun lateCodecStartupDoesNotLoseEntireReferenceChain() {
        // Model the 117 runs. The first packet is held by MediaCodec setup,
        // then one more is consumed before the producer's next tick.
        for ((key, readyMs, tickMs) in listOf(Triple(idr,599L,603L),Triple(hevc,580L,615L))) {
            val h265 = key === hevc
            val peak = if (h265) 18 else 16
            for (signal in listOf(false,true)) {
                val q = VideoQueue()
                q.offer(key,h265,0)
                assertSame(key,q.next(0) { 0L })
                val backlog = {
                    repeat(peak) { q.offer(delta,h265,(it+1)*32_000_000L) }
                }
                if (signal) q.configure({ readyMs*1_000_000L },backlog) else backlog()
                assertSame(delta,q.next(0) { readyMs*1_000_000L })
                q.offer(delta,h265,tickMs*1_000_000L)
                repeat(peak) { index ->
                    val packet = q.next(0) { (tickMs+index*2)*1_000_000L }
                    if (signal) assertSame(delta,packet) else assertNull(packet)
                }
                repeat(28-peak) { index ->
                    val now = (tickMs+40+index*32)*1_000_000L
                    q.offer(delta,h265,now)
                    q.next(0) { now }
                }
                assertEquals(peak,q.peak)
                assertEquals(if (signal) 0 else 28,q.dropped)
                assertEquals(if (signal) 0 else 29-peak,q.waitingDrops)
                assertEquals(if (signal) -1L else tickMs,q.overflowAtMs)
            }
        }
    }

    @Test fun setupInProgressStillHasAbsoluteDeadline() {
        val q = VideoQueue()
        repeat(12) { q.offer(delta,false,it*40_000_000L) }
        q.configure({ 910_000_000L }) {
            q.offer(delta,false,605_000_000L)
            assertEquals(0,q.dropped)
            q.offer(idr,false,900_000_000L)
            assertEquals(13,q.dropped)
            assertSame(idr,q.next(0))
        }
    }

    @Test fun stalledDecoderOrSurfaceChangeCannotRenewGrace() {
        val q = VideoQueue()
        repeat(12) { q.offer(delta,false,it*40_000_000L) }
        q.configure({ 599_000_000L }) {}
        q.offer(delta,false,610_000_000L)
        assertEquals(0,q.dropped)
        q.configure({ 710_000_000L }) {
            q.offer(idr,false,700_000_000L)
            assertEquals(13,q.dropped)
        }
    }

    @Test fun failedSetupDoesNotClaimProgress() {
        val q = VideoQueue()
        repeat(12) { q.offer(delta,false,it*40_000_000L) }
        assertThrows(IllegalStateException::class.java) {
            q.configure({ 599_000_000L }) { error("setup") }
        }
        q.offer(idr,false,603_000_000L)
        assertSame(idr,q.next(0))
        assertEquals(12,q.dropped)
    }

    @Test fun shrinkingColdBacklogKeepsReferencesUntilCaughtUp() {
        for (key in listOf(idr,hevc)) {
            val h265 = key === hevc
            val q = VideoQueue()
            q.offer(key,h265,0)
            q.next(0) { 0L }
            q.configure({ 650_000_000L }) {
                repeat(14) { q.offer(delta,h265,(it+1)*32_000_000L) }
            }
            q.offer(delta,h265,730_000_000L)
            repeat(5) { q.next(0) { 740_000_000L + it*4_000_000L } }
            q.started = true
            q.offer(delta,h265,764_000_000L)
            repeat(11) { assertSame(delta,q.next(0) { 770_000_000L + it*3_000_000L }) }
            assertEquals(0,q.dropped)
            assertEquals(0,q.waitingDrops)
        }
    }

    @Test fun shrinkingBacklogCannotDeferFreshKeyStallOrDeadline() {
        for ((incoming, consumed, tick) in listOf(
            Triple(idr,5,764L), Triple(delta,1,764L), Triple(delta,5,900L)
        )) {
            val q = VideoQueue()
            q.configure({ 650_000_000L }) {
                repeat(14) { q.offer(delta,false,it*32_000_000L) }
            }
            q.offer(delta,false,730_000_000L)
            repeat(consumed) { q.next(0) { tick*1_000_000L-1 } }
            q.offer(incoming,false,tick*1_000_000L)
            assertEquals(tick,q.overflowAtMs)
            if (incoming === idr) assertSame(idr,q.next(0)) else assertNull(q.next(0))
        }
    }
}
