package local.stream

import android.media.AudioFormat
import android.media.AudioTrack

internal class Playback(private val preferOboe: Boolean = true) {
    companion object { init { System.loadLibrary("stream") } }
    private external fun openOutput(): Long
    private external fun writeOutput(handle: Long, data: ByteArray, offsetFrames: Int, timeoutNs: Long): Int
    private external fun closeOutput(handle: Long)
    private val queue = PcmQueue()
    private val thread = Thread({ play() }, "stream-audio").also { it.start() }

    val generation get() = queue.generation
    fun allow(value: Boolean) = queue.allow(value)
    fun submit(epoch: Long, data: ByteArray) = queue.submit(epoch,data)
    fun cancel() = queue.finish(drain=false)

    fun close(drain: Boolean = false) {
        queue.finish(drain)
        thread.join()
        queue.finish(drain=false)
    }

    private fun play() {
        val audioPriority = runCatching {
            android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_AUDIO)
        }.isSuccess
        var output = 0L
        var opened = 0L
        var track: AudioTrack? = null
        var fallbackFrames = 0L
        var retryAt = 0L
        fun releaseTrack() {
            val old = track ?: return
            track = null
            runCatching { old.pause(); old.flush() }
            old.release()
        }
        var frames = 0L
        var shortWrites = 0L
        var recovered = 0L
        var invalidated = 0L
        try {
            while (queue.running()) {
                val packet = queue.poll()
                val current = generation
                if (opened != current) {
                    if (output != 0L) closeOutput(output)
                    output = 0L
                    releaseTrack()
                    retryAt = 0L
                    opened = current
                    if (preferOboe && queue.active(current)) {
                        output = openOutput()
                        if (output != 0L) queue.opened()
                    }
                }
                if (packet == null || packet.generation != generation || packet.generation != opened) continue
                val data = packet.bytes
                var first = true
                val total = data.size/4
                val accepted = writePcm(total, { queue.active(packet.generation) }) { offset, timeout ->
                    val count = if (output != 0L) {
                        val n = writeOutput(output, data, offset, timeout)
                        if (n >= 0) {
                            frames += n
                            n
                        } else {
                            // Retain the offset when switching to the fallback.
                            closeOutput(output)
                            output = 0L
                            0
                        }
                    } else {
                        if (retryAt != 0L && System.nanoTime() - retryAt < 0) return@writePcm -1
                        try {
                            val fallback = track ?: AudioTrack.Builder()
                                .setAudioFormat(AudioFormat.Builder().setSampleRate(48000)
                                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT).build())
                                .setBufferSizeInBytes(maxOf(19200, AudioTrack.getMinBufferSize(48000,
                                    AudioFormat.CHANNEL_OUT_STEREO,AudioFormat.ENCODING_PCM_16BIT)))
                                .build().also { track = it; it.play(); queue.opened() }
                            if (!queue.active(packet.generation)) return@writePcm -1
                            val bytes = fallback.write(data,offset*4,data.size-offset*4,AudioTrack.WRITE_NON_BLOCKING)
                            check(bytes >= 0 && bytes%4 == 0)
                            fallbackFrames += bytes/4
                            bytes/4
                        } catch (_: RuntimeException) {
                            releaseTrack()
                            retryAt = System.nanoTime()+250_000_000L
                            -1
                        }
                    }
                    if (count > 0 && frames + fallbackFrames == count.toLong()) queue.accepted()
                    if (!first && count > 0) recovered += count
                    first = false
                    count
                }
                if (queue.active(packet.generation)) shortWrites += total-accepted
                else invalidated += total-accepted
            }
        } catch (_: RuntimeException) {
            android.util.Log.w("StreamAudio","Saída de áudio indisponível")
        } finally {
            if (output != 0L) closeOutput(output)
            releaseTrack()
            android.util.Log.i("StreamAudio", "Oboe frames=$frames queueDrops=${queue.dropped} shortWrites=$shortWrites AudioTrack frames=$fallbackFrames recovered=$recovered invalidated=$invalidated audioPriority=$audioPriority ${queue.metrics()}")
        }
    }
}
