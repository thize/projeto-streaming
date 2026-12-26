package local.stream

/** UI thread only. One playback profile per session, with no history on disk. */
internal class SessionDiagnostics(private val economy: Boolean) {
    enum class Health { GOOD, WARN, BAD }
    val bitrate = SessionBitrate()
    var rtt: String? = null
    var resolution: String? = null
    var sound: String? = null
    @Volatile private var decodeUsEma = 0L
    private var lastFpsAt = -1L
    private var lastFpsFrames = 0
    private var lastRecentFps = 0.0
    private var lastOverlayDrops = 0
    private var start: Long? = null
    private var pauseStart: Long? = null
    private var pausedMs = 0L
    private var interruptions = 0
    private var nextSample = 0L
    private var lastSample: Long? = null
    private val csv = StringBuilder("platform,profile,elapsed_s,frames,battery_pct,thermal,charging,interruptions,brightness_pct\n")
    var recording = false
        private set
    fun beginRecording() {
        check(start == null)
        recording = true
    }
    private var rowStart = csv.length
    private var initial: Int? = null
    private var current: Int? = null
    private var chargingObserved = false
    private var heat: Int? = null
    private var peak: Int? = null
    private var saver = false
    val limit get() = FrameBudget.limit(economy, saver, heat ?: 0)

    fun power(now: Long, thermal: Int, saving: Boolean) {
        if (start == null) start = now
        saver = saving
        heat = thermal.takeIf { it in 0..6 }
        heat?.let { peak = maxOf(peak ?: it, it) }
    }

    fun sampleDue(now: Long) = now >= nextSample

    fun sample(now: Long, frames: Int, percent: Int, charging: Boolean?, brightness: Int?) {
        val origin = start ?: return
        if (now < (lastSample ?: origin)) return
        current = percent.takeIf { it in 0..100 }
        if (lastSample == null) initial = current
        chargingObserved = chargingObserved || charging == true
        val elapsed = now - origin
        nextSample = origin + (elapsed / 30_000 + 1) * 30_000
        if (now == lastSample) csv.setLength(rowStart)
        lastSample = now
        if (!recording) return
        rowStart = csv.length
        csv.append("android,").append(if (economy) "economy," else "auto,")
            .append(elapsed/1000).append('.').append((elapsed%1000).toString().padStart(3,'0'))
            .append(',').append(frames).append(',').append(current ?: "")
            .append(',').append(heat ?: "").append(',').append(when(charging) {
                true -> "1"
                false -> "0"
                null -> ""
            }).append(',').append(interruptions).append(',')
            .append(brightness?.takeIf { it in 0..100 } ?: "").append('\n')
    }

    fun export() = if (recording && lastSample != null) csv.toString() else null

    fun pause(now: Long, value: Boolean) {
        if (start == null) return
        if (value) {
            if (pauseStart == null) {
                pauseStart = now
                interruptions++
            }
        } else {
            pauseStart?.let { pausedMs += now - it }
            pauseStart = null
        }
    }

    private fun duration(ms: Long) = "%d:%02d:%02d".format(ms/3600000, ms/60000%60, ms/1000%60)
    private fun level(value: Int?) = when (value) {
        0 -> "normal"
        1 -> "leve"
        2 -> "moderado"
        3 -> "severo"
        4 -> "crítico"
        5 -> "emergência"
        6 -> "desligamento"
        else -> "—"
    }

    fun recordDecodeMs(ms: Double) {
        if (!ms.isFinite() || ms < 0.0) return
        val us = (ms.coerceAtMost(500.0) * 1000.0).toLong()
        val prev = decodeUsEma
        decodeUsEma = if (prev == 0L) us else (prev * 7L + us * 3L) / 10L
    }

    val decodeMs: Double get() = decodeUsEma / 1000.0

    fun health(droppedDelta: Int = 0): Health {
        val dec = decodeMs
        val thermal = heat ?: 0
        if (thermal >= 4 || dec >= 16.0 || droppedDelta >= 10) return Health.BAD
        if (thermal >= 2 || dec >= 8.0 || droppedDelta >= 3) return Health.WARN
        return Health.GOOD
    }

    fun overlay(
        now: Long,
        codec: String,
        rendered: Int,
        limited: Int,
        dropped: Int,
        waitingDrops: Int = 0,
        rescuedKeys: Int = 0
    ): Pair<Health, String> {
        val origin = start ?: now
        val active = ((pauseStart ?: now) - origin - pausedMs).coerceAtLeast(0)
        if (lastFpsAt < 0L) {
            lastFpsAt = now
            lastFpsFrames = rendered
            lastRecentFps = if (rendered == 0) 0.0 else rendered * 1000.0 / active.coerceAtLeast(1000L)
        } else if (now - lastFpsAt >= 500L) {
            val dt = (now - lastFpsAt).coerceAtLeast(1L)
            lastRecentFps = ((rendered - lastFpsFrames).coerceAtLeast(0)) * 1000.0 / dt
            lastFpsAt = now
            lastFpsFrames = rendered
        }
        val dropDelta = (dropped - lastOverlayDrops).coerceAtLeast(0)
        lastOverlayDrops = dropped
        val state = health(dropDelta)
        val dec = decodeMs
        val text = buildString {
            append("● STREAM  ·  ").append(codec.ifEmpty { "MediaCodec" })
                .append("  ·  ").append(resolution ?: "aguardando")
            append("\nFPS     ")
            if (rendered == 0) append("aguardando vídeo")
            else append("%.1f tela".format(lastRecentFps))
            if (limit > 0) append(" (lim $limit)")
            if (dec > 0.05) append("  ·  Dec %.1f ms".format(dec))
            append("\nRede    ").append(rtt?.let { "$it ms" } ?: "—")
            val rate = bitrate.summary()
            if (rate.isNotEmpty()) append(" ").append(rate)
            sound?.let { append("\nSom     ").append(it) }
            append("\nFila    Lim ").append(limited).append("  ·  Desc ").append(dropped)
            if (waitingDrops > 0 || rescuedKeys > 0) {
                append(" (esp ").append(waitingDrops).append(" · resg ").append(rescuedKeys).append(")")
            }
            append("\nEnergia ").append(current?.let { "$it%" } ?: "—")
            if (chargingObserved) append("⚡")
            append("  ·  Térm ").append(level(heat))
            append("  ·  ").append(duration(now - origin))
            append("\nPerfil  ").append(if (economy) "Econômico" else "Automático")
            if (saver) append(" · econ. SO")
            if (recording) append(" · medindo")
        }
        return state to text
    }

    fun report(now: Long, rendered: Int, limited: Int, dropped: Int): String = buildString {
        val origin = start ?: now
        val active = ((pauseStart ?: now) - origin - pausedMs).coerceAtLeast(0)
        append(if (economy) "Econômico" else "Automático")
        if (saver) append(" · economia do sistema")
        if (limit > 0) append(" · limite $limit fps")
        append(bitrate.details())
        append("\nSessão ${duration(now-origin)} · ativa ${duration(active)}")
        append("\nBateria ${initial?.let { "$it%" } ?: "—"} → ${current?.let { "$it%" } ?: "—"}")
        if (chargingObserved) append(" · recarga detectada")
        append("\nTérmico ${level(heat)} · pico ${level(peak)}")
        append(if (rendered == 0) "\nAguardando vídeo" else
            "\n%.1f fps enviados à tela".format(rendered * 1000.0 / active.coerceAtLeast(1000L)))
        append("\nOmitidos pelo limite $limited · descartes na fila $dropped")
        sound?.let { append("\nSom $it") }
    }
}

/** Decoder thread only. Pairs each output with its input by PTS: a decoder may hold several frames. */
internal class DecodeClock {
    private val stamps = LongArray(64) { -1L }
    private val started = LongArray(64)
    private var next = 0

    fun submit(ptsUs: Long, now: Long) {
        stamps[next] = ptsUs
        started[next] = now
        next = (next + 1) % stamps.size
    }

    fun elapsedMs(ptsUs: Long, now: Long): Double? {
        val i = stamps.indexOf(ptsUs)
        return if (i < 0) null else (now - started[i]) / 1_000_000.0
    }
}
