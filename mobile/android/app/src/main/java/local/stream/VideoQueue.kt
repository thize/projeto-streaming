package local.stream

import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/** One producer (QUIC) and one consumer (MediaCodec). Never wait on the network thread. */
internal class VideoQueue {
    private companion object {
        const val LIVE_AGE_NS = 250_000_000L
        const val PROGRESS_NS = 100_000_000L
    }
    data class Packet(val data: ByteArray, val arrival: Long)
    // During a cold start 600 ms can contain 36 frames at 60 fps.
    // Bound the bytes independently of frame rate and stream dimensions.
    private val queue = ArrayBlockingQueue<Packet>(36)
    private val bytes = AtomicInteger()
    private val maxBytes = 8*1024*1024
    private fun append(packet: Packet) {
        bytes.addAndGet(packet.data.size)
        check(queue.offer(packet))
    }
    private var start: Long? = null
    private var caughtUp = false
    private var previousDepth = 0
    @Volatile private var lastConsumed: Long? = null
    @Volatile private var configuring = false
    @Volatile private var firstReady: Long? = null
    private var needKey = false
    private var askedKey = false
    @Volatile var started = false
    @Volatile var dropped = 0
        private set
    @Volatile var waitingDrops = 0
        private set
    @Volatile var rescuedKeys = 0
        private set
    var peak = 0
        private set
    var overflowAtMs = -1L
        private set
    var peakWaitMs = 0L
        private set

    // Decoder thread only. A later surface replacement must not renew startup.
    fun <T> configure(clock: () -> Long = System::nanoTime, create: () -> T): T {
        if (firstReady != null) return create()
        configuring = true
        return try {
            create().also { firstReady = clock() }
        } finally {
            configuring = false
        }
    }

    /** True when the computer has to be asked for a keyframe, once for each run of drops. */
    fun offer(data: ByteArray, hevc: Boolean, now: Long = System.nanoTime()): Boolean {
        val origin = start ?: now.also { start = it }
        val oldest = queue.peek()
        // Packets can arrive together after a scheduler pause or QUIC retransmission.
        // Only abandon a live GOP when the backlog is actually old or storage is full.
        if (started && queue.size < 6) caughtUp = true
        // A cold codec may already be draining the backlog when its initial
        // budget expires. Preserve references briefly while progress continues.
        val consumed = lastConsumed
        // After a slow configure, the oldest reference can still be >500 ms
        // old even when decoding now outpaces the stream. Compare depths before
        // consecutive offers: a decrease requires consuming at least two units.
        // Never defer an incoming key, storage pressure or the startup deadline.
        val depth = queue.size
        val shrinking = depth < previousDepth
        previousDepth = depth
        val draining = consumed != null && now - consumed in 0L..PROGRESS_NS &&
            oldest != null && (now - oldest.arrival < 500_000_000L ||
                (shrinking && firstReady != null && !caughtUp && now - origin < 900_000_000L &&
                    !ParameterSets.keyFrame(data,hevc)))
        // next() consumed the first access unit *before* MediaCodec.configure.
        // At 600 ms the decoder may only just be ready. Allow one progress
        // interval to drain its references, within the same absolute deadline.
        val startingDecoder = configuring || firstReady?.let { now - it <= PROGRESS_NS } == true
        val startup = !caughtUp && (now - origin < 600_000_000L ||
            ((draining || startingDecoder) && now - origin < 900_000_000L))
        val capacity = if (startup) 36 else 18
        val overdue = !startup && oldest != null && now - oldest.arrival >= LIVE_AGE_NS
        // A small backlog is safe to decode unless a fresh random-access frame
        // can replace it immediately. Never skip an arbitrary reference frame.
        val tooLarge = data.size > maxBytes
        val pressure = queue.size >= capacity || data.size > maxBytes - bytes.get()
        if (pressure || overdue || needKey) {
            val incomingKey = !tooLarge && ParameterSets.keyFrame(data,hevc)
            if (pressure || (overdue && (queue.size >= 6 || incomingKey))) {
                recover(capacity, maxBytes - data.size, incomingKey, hevc, now, startup, origin)
            }
            if (tooLarge || (needKey && !incomingKey)) {
                if (!tooLarge) waitingDrops++
                dropped++
                // A keyframe that does not fit has to be asked for again.
                if (tooLarge && ParameterSets.keyFrame(data,hevc)) askedKey = false
                val ask = needKey && !askedKey
                if (ask) askedKey = true
                return ask
            }
        }
        needKey = false
        askedKey = false
        append(Packet(data,now))
        peak = maxOf(peak,queue.size)
        return false
    }

    private fun recover(capacity: Int, room: Int, incomingKey: Boolean, hevc: Boolean,
                        now: Long, startup: Boolean, origin: Long) {
        val stale = ArrayList<Packet>()
        queue.drainTo(stale)
        val size = stale.sumOf { it.data.size }
        bytes.addAndGet(-size)
        // The consumer may have advanced between peek() and drainTo().
        // Recheck the drained snapshot before breaking the chain.
        val expired = !startup && stale.isNotEmpty() && now - stale.first().arrival >= LIVE_AGE_NS
        if (stale.size < capacity && size <= room && !(expired && (stale.size >= 6 || incomingKey))) {
            stale.forEach(::append)
            return
        }
        if (overflowAtMs < 0) overflowAtMs = (now - origin) / 1_000_000L
        // The newest independent frame gives the shortest decodable suffix.
        // Stop scanning as soon as even this suffix would exceed a live limit.
        if (!incomingKey && room >= 0) {
            var remaining = room
            for (index in stale.indices.reversed()) {
                val packet = stale[index]
                remaining -= packet.data.size
                if (remaining < 0 || stale.size - index >= capacity ||
                    now - packet.arrival >= LIVE_AGE_NS) break
                if (ParameterSets.keyFrame(packet.data,hevc)) {
                    rescuedKeys++
                    dropped += index
                    for (i in index until stale.size) append(stale[i])
                    return
                }
            }
        }
        dropped += stale.size
        needKey = true
    }

    fun next(timeoutMs: Long, clock: () -> Long = System::nanoTime): ByteArray? {
        val packet = queue.poll(timeoutMs,TimeUnit.MILLISECONDS) ?: return null
        bytes.addAndGet(-packet.data.size)
        val now = clock()
        lastConsumed = now
        peakWaitMs = maxOf(peakWaitMs,(now-packet.arrival)/1_000_000L)
        return packet.data
    }
    fun isNotEmpty() = queue.isNotEmpty()
    fun clear() {
        val stale = ArrayList<Packet>()
        queue.drainTo(stale)
        bytes.addAndGet(-stale.sumOf { it.data.size })
    }
}
