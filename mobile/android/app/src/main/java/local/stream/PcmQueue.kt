package local.stream

import java.util.ArrayDeque
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/** A full queue replaces its oldest packet atomically with respect to poll.
 * Neither the timed wait nor the native output holds the queue lock. */
internal class PcmQueue(private val clock: () -> Long = System::nanoTime) {
    data class Chunk(val generation: Long, val bytes: ByteArray)
    private val packets = ArrayDeque<Chunk>(16)
    private val lock = ReentrantLock()
    private val changed = lock.newCondition()
    @Volatile var generation = 0L
        private set
    private var done = false
    var dropped = 0L
        private set
    private val start = clock()
    private var focusMs = -1L
    private var openedMs = -1L
    private var firstWriteMs = -1L
    private var initialDrops = 0L
    private fun elapsed() = (clock() - start) / 1_000_000L

    fun opened() = lock.withLock {
        if (openedMs < 0) openedMs = elapsed()
    }
    fun accepted() = lock.withLock {
        if (firstWriteMs < 0) firstWriteMs = elapsed()
    }
    fun metrics() = lock.withLock {
        "focusMs=$focusMs openedMs=$openedMs firstWriteMs=$firstWriteMs " +
            "dropsBeforeWrite=$initialDrops dropsAfterWrite=${dropped-initialDrops}"
    }

    fun active(epoch: Long) = epoch % 2L == 1L && epoch == generation

    fun allow(value: Boolean) = lock.withLock {
        if (done && value) return@withLock
        if (value != active(generation)) {
            if (value && focusMs < 0) focusMs = elapsed()
            generation++
            packets.clear()
            changed.signal()
        }
    }

    fun submit(epoch: Long, data: ByteArray): Boolean = lock.withLock {
        if (done || !active(epoch)) return false
        if (packets.size == 16) {
            dropped += packets.removeFirst().bytes.size/4
            if (firstWriteMs < 0) initialDrops = dropped
        }
        packets.addLast(Chunk(epoch,data))
        changed.signal()
        true
    }

    fun finish(drain: Boolean) = lock.withLock {
        if (!drain) allow(false)
        done = true
        changed.signal()
    }

    fun running() = lock.withLock { !done || packets.isNotEmpty() }
    fun poll(timeoutMs: Long = 15): Chunk? = lock.withLock {
        val epoch = generation
        var remaining = TimeUnit.MILLISECONDS.toNanos(timeoutMs)
        while (!done && packets.isEmpty() && remaining > 0 && generation == epoch) {
            remaining = changed.awaitNanos(remaining)
        }
        packets.pollFirst()
    }
}

/**
 * Stereo PCM16. Advance by accepted frames only. Split the old two 10 ms
 * Oboe calls into cancellable slices under one deadline for the whole packet.
 */
internal inline fun writePcm(
    frames: Int, active: () -> Boolean,
    clock: () -> Long = System::nanoTime,
    waitForSpace: (Long) -> Unit = java.util.concurrent.locks.LockSupport::parkNanos,
    write: (Int, Long) -> Int
): Int {
    val start = clock()
    var offset = 0
    var attempts = 0
    while (offset < frames && attempts++ < 16 && active()) {
        val remaining = 20_000_000L - (clock() - start)
        if (remaining <= 0) break
        val count = write(offset, minOf(remaining,5_000_000L))
        if (count !in 0..frames-offset) break
        offset += count
        if (count == 0 && active()) {
            val left = 20_000_000L - (clock() - start)
            if (left > 0) waitForSpace(minOf(left,1_000_000L))
        }
    }
    return offset
}
