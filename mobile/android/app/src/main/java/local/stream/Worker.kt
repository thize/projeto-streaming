package local.stream

import androidx.core.content.edit

import android.content.Context
import android.media.*
import android.net.wifi.WifiManager
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.view.Surface
import java.security.KeyStore
import javax.crypto.*
import javax.crypto.spec.GCMParameterSpec

class Vault(context: Context) {
    private val store = context.getSharedPreferences("computers", Context.MODE_PRIVATE)
    private companion object {
        // Shared across Activity recreation. Never expose a provisional credential.
        val pending = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    }
    val hosts get() = store.all.keys.filterNotTo(mutableSetOf()) { it in pending }
    private fun key(): SecretKey {
        val keys = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (keys.getKey("stream", null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance("AES", "AndroidKeyStore")
        generator.init(KeyGenParameterSpec.Builder("stream", KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes("GCM").setEncryptionPaddings("NoPadding").build())
        return generator.generateKey()
    }
    private fun encrypt(ip: String, data: ByteArray): String {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        cipher.updateAAD(ip.toByteArray())
        return Base64.encodeToString(cipher.iv + cipher.doFinal(data), Base64.NO_WRAP)
    }
    @Suppress("UseKtx") // PairingWrite.save() requires Editor.commit()'s Boolean return value.
    internal fun save(ip: String, data: ByteArray, write: PairingWrite = PairingWrite()): Boolean {
        // Event 3 registers a new host. Never replace a competing or existing record.
        if (ip.isEmpty() || !pending.add(ip)) return false
        try {
            if (store.contains(ip)) return false
            return write.save(
                prepare = { encrypt(ip,data) },
                commit = { store.edit().putString(ip,it).commit() }
            )
        } finally {
            pending.remove(ip)
        }
    }
    fun read(ip: String): String {
        check(ip !in pending)
        val saved = store.getString(ip, null) ?: return ""
        check(ip !in pending)
        val data = Base64.decode(saved, Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, data, 0, 12))
        cipher.updateAAD(ip.toByteArray())
        return cipher.doFinal(data, 12, data.size - 12).decodeToString()
    }
    fun forget(ip: String) = store.edit { remove(ip) }
}

class Worker internal constructor(private val ui: SessionHost, val ip: String, surface: Surface?, private val fixtureAudio:Boolean=false) {
    companion object { init { System.loadLibrary("stream") } }
    private external fun create(): Long
    private external fun runSession(handle: Long, addr: String, token: String)
    private external fun profile(handle: Long, width: Int, height: Int, fps: Int, kbps: Int)
    private external fun keyframe(handle: Long)
    private external fun voice(handle: Long, samples: ShortArray)
    private external fun stop(handle: Long)
    private external fun release(handle: Long)
    private external fun input(handle: Long,x: Int,y: Int,buttons: Int,keys: Int,absolute: Boolean)
    private external fun gamepad(handle: Long, slot: Int, attached: Boolean, buttons: Int, lt: Int, rt: Int, lx: Int, ly: Int, rx: Int, ry: Int): Boolean
    private external fun keyScancode(handle: Long, scan: Int, extended: Boolean, pressed: Boolean): Boolean
    private external fun scroll(handle: Long, vertical: Int, horizontal: Int): Boolean
    private external fun inputAlive(handle: Long, focused: Boolean)
    private external fun cameraVirtual(handle: Long, jpeg: ByteArray): Boolean
    private external fun closeApp(handle: Long, index: Int): Boolean
    private external fun launch(handle: Long, index: Int): Boolean
    private external fun shareText(handle: Long, text: ByteArray): Boolean
    private external fun revokeCapture(handle: Long, mask: Int)
    private val handle = create()
    private val capture = CaptureGate(handle, ::revokeCapture)
    private external fun preview(handle: Long, pixels: ByteArray)
    private val wantCamera = ip.isNotEmpty() && ui.nextAccess.camera
    private var source: Preview? = null
    val cameraAllowed get() = !stopped && wantCamera && capture.allowed(CaptureGate.CAMERA)
    val voiceAllowed get() = !stopped && wantVoice && capture.allowed(CaptureGate.MIC)
    fun frame(data: ByteArray) {
        if (cameraAllowed) capture.submit(CaptureGate.CAMERA) { preview(it,data) }
    }
    internal fun virtualFrame(jpeg: ByteArray): Boolean {
        if (!cameraAllowed || !VirtualCameraFrame.isValidJpeg(jpeg)) return false
        var queued = false
        capture.submit(CaptureGate.CAMERA) { h -> queued = cameraVirtual(h, jpeg) }
        return queued
    }
    internal fun sendGamepad(snap: GamepadSnapshot): Boolean {
        // Unplugging goes through while paused, or the computer would keep the controller.
        if (stopped || (paused && snap.attached) || snap.slot !in 0 until GamepadBridge.MAX_SLOTS) return false
        var queued = false
        capture.submit(0) { h ->
            queued = gamepad(h, snap.slot, snap.attached, snap.buttons, snap.lt, snap.rt, snap.lx, snap.ly, snap.rx, snap.ry)
        }
        return queued
    }
    internal fun sendKeyScancode(sc: Scancode, pressed: Boolean): Boolean {
        if (stopped || paused || sc.scan !in 1..0x7E) return false
        var queued = false
        capture.submit(0) { h -> queued = keyScancode(h, sc.scan, sc.extended, pressed) }
        return queued
    }
    /** 120 is one wheel notch; positive scrolls up and to the right. */
    fun sendScroll(vertical: Int, horizontal: Int = 0) {
        if (!stopped && !paused && (vertical != 0 || horizontal != 0)) capture.submit(0) { scroll(it, vertical, horizontal) }
    }
    // Held keys stay down on the computer only while the interface keeps reporting.
    fun alive(focused: Boolean) {
        if (!stopped && !(paused && focused)) capture.submit(0) { inputAlive(it, focused) }
    }
    fun showCamera() {
        if (cameraAllowed && ui.activity.hasWindowFocus() && source == null) {
            source = Preview(ui.activity,this).also { it.start() }
        }
    }
    private fun closePreview() {
        source?.close()
        source = null
        ui.event(this,17,"off")
    }
    fun hideCamera() {
        capture.revoke(CaptureGate.CAMERA)
        closePreview()
    }
    fun suspendCapture() {
        capture.revoke(CaptureGate.BOTH)
        recording = false
        closePreview()
    }
    internal val catalogAccess = CatalogAccess(ip.isNotEmpty() && ui.nextAccess.library)
    internal val textExchange = TextExchange(ip.isNotEmpty() && ui.nextAccess.exchange)
    fun requestApp(index: Int, close: Boolean) = !stopped && catalogAccess.allowed &&
        if (close) closeApp(handle,index) else launch(handle,index)
    internal fun sendText(review: TextExchange.Review, value: String) =
        textExchange.send(review,value) { !stopped && !paused && shareText(handle,it) }
    private var codec: MediaCodec? = null
    @Volatile private var audio: Playback? = null
    @Volatile private var paused = false
    @Volatile private var audioEnabled = false
    private var mutedFrames = 0
    private var resumedPCM = 0
    @Volatile private var hiddenFrames = 0
    val hasSound get() = listen
    fun sound(allow: Boolean) {
        audioEnabled = allow && !paused && !stopped
        audio?.allow(audioEnabled)
    }
    fun pause(value: Boolean) {
        diagnostics.pause(android.os.SystemClock.elapsedRealtime(), value)
        paused = value
        textExchange.pause(value)
        if (value) {
            suspendCapture()
            sound(false)
        }
    }
    private val info = MediaCodec.BufferInfo()
    private val listen = ui.listen || fixtureAudio
    private var decodedFrames=0L
    private var nonSilentFrames=0L
    private val wantVoice = ip.isNotEmpty() && ui.nextAccess.microphone
    @Volatile private var recording = false
    private var recorder: Thread? = null
    fun mute() {
        capture.revoke(CaptureGate.MIC)
        recording = false
    }
    private fun startMic() {
        if (!voiceAllowed) return
        recording = true
        recorder = Thread {
            var mic: AudioRecord? = null
            try {
                check(ui.activity.checkSelfPermission(android.Manifest.permission.RECORD_AUDIO) == android.content.pm.PackageManager.PERMISSION_GRANTED)
                val minimum = AudioRecord.getMinBufferSize(48000,AudioFormat.CHANNEL_IN_MONO,AudioFormat.ENCODING_PCM_16BIT)
                val source = AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION,48000,AudioFormat.CHANNEL_IN_MONO,
                    AudioFormat.ENCODING_PCM_16BIT,maxOf(minimum,4800))
                mic = source
                if (!recording || !voiceAllowed) return@Thread
                source.startRecording()
                check(source.recordingState == AudioRecord.RECORDSTATE_RECORDING)
                notify(11,"on")
                val samples = ShortArray(240)
                while (recording && voiceAllowed) {
                    val n = source.read(samples,0,240,AudioRecord.READ_BLOCKING)
                    check(n > 0)
                    if (n == 240 && recording && voiceAllowed) capture.submit(CaptureGate.MIC) { voice(it,samples) }
                }
            } catch (_: Exception) {
                mute()
                notify(11,"off")
            } finally {
                mic?.release()
                recording = false
            }
        }.also { it.start() }
    }
    // A SurfaceHolder may reuse the same Java Surface for a new native window.
    private class Output(val surface: Surface)
    @Volatile private var output = surface?.let { Output(it) }
    private var bound: Output? = null
    private var switches = 0
    private var framesAfterSwitch = 0
    private var recreate = false
    private var askedKey = false
    private fun requestKeyframe() {
        capture.submit(0, ::keyframe)
    }
    private var pending = 0
    @Volatile private var waiting: java.util.concurrent.CountDownLatch? = null
    fun setSurface(surface: Surface?) {
        if (surface == null) {
            waiting = java.util.concurrent.CountDownLatch(1)
            output = null
        } else {
            output = Output(surface)
            waiting?.countDown()
            waiting = null
        }
    }

    private fun releaseDecoder() {
        runCatching { codec?.release() }
        codec = null
        bound = null
        pending = 0
    }
    private fun decode(data: ByteArray?) {
        // Keep the codec and its reference frames over a short SurfaceView replacement.
        // Only the decoder thread waits. Cancellation wakes it immediately.
        if (output == null && codec != null && !stopped)
            waiting?.await(200,java.util.concurrent.TimeUnit.MILLISECONDS)
        if (stopped) return
        val target = output
        if (target == null || !target.surface.isValid) {
            if (codec != null) {
                releaseDecoder()
                recreate = true
            }
            askedKey = false
            return
        }
        if (bound != null && target !== bound) {
            try {
                codec!!.setOutputSurface(target.surface)
                bound = target
                switches++
            } catch (_: Exception) {
                releaseDecoder()
                recreate = true
            }
        }
        try {
            if (data == null) {
                if (pending > 0) codec?.let { drain(it) }
            } else {
                if (recreate && !ParameterSets.keyFrame(data,params.hevc)) {
                    if (!askedKey) {
                        askedKey = true
                        requestKeyframe()
                    }
                    return
                }
                askedKey = false
                video(data,target)
            }
        } catch (e: Exception) {
            if (target === output && target.surface.isValid) throw e
            releaseDecoder()
            recreate = true
        }
    }
    private val packets = VideoQueue()
    private val preferLowLatency = ui.lowLatency
    private var decoderMode = "normal"
    private var configureMs = 0L
    @Volatile private var videoEnded = false
    private var decoderThread: Thread? = null
    private fun enqueue(data: ByteArray) {
        if (packets.offer(data,videoCodec=="HEVC")) requestKeyframe()
        if (decoderThread==null) {
            decoderThread = Thread({
                try {
                    while (!stopped && (!videoEnded || packets.isNotEmpty())) {
                        val bytes=packets.next(if (pending > 0) 4 else 20)
                        if (!stopped) decode(bytes)
                    }
                    if (!stopped && bound === output) codec?.let { finishVideo(it) }
                } catch (_: Exception) {
                    if (!stopped) {
                        notify(8,"Não foi possível decodificar o vídeo.")
                        cancel()
                    }
                } finally {
                    packets.clear()
                    releaseDecoder()
                }
            },"stream-decoder").also { it.start() }
        }
    }
    @Volatile var videoCodec = ""
        private set
    private val budget = FrameBudget()
    internal val diagnostics = SessionDiagnostics(ui.economy)
    @Volatile var frameLimit = ui.frameLimit()
    @Volatile var rendered = 0
        private set
    @Volatile private var limited = 0
    internal val droppedFrames get() = packets.dropped
    fun announceRate(text: String) {
        if (diagnostics.bitrate.announce(text) && LOCAL_FIXTURES && fixtureAudio)
            android.util.Log.i("StreamAudio","SessionTarget=$text")
    }

    fun metrics(): String {
        val dropped = packets.dropped
        val report = diagnostics.report(android.os.SystemClock.elapsedRealtime(), rendered, limited, dropped)
        if (dropped == 0) return report
        return report + "\nDescartes à espera de quadro-chave: ${packets.waitingDrops} · resgates: ${packets.rescuedKeys}"
    }
    internal fun overlayMetrics(): Pair<SessionDiagnostics.Health, String> =
        diagnostics.overlay(
            android.os.SystemClock.elapsedRealtime(),
            videoCodec,
            rendered,
            limited,
            packets.dropped,
            packets.waitingDrops,
            packets.rescuedKeys
        )
    private val params = ParameterSets()
    private var frame = 0L
    private val decodeClock = DecodeClock()
    private val pairing = PairingWrite()
    @Volatile private var invitationToSave: String? = null
    @Volatile private var stopped = false
    fun cancel() {
        pairing.cancel()
        textExchange.revoke()
        stopped = true
        audio?.cancel()
        waiting?.countDown()
        capture.revoke(CaptureGate.BOTH)
        capture.submit(0, ::stop)
        ui.activity.runOnUiThread { suspendCapture() }
    }
    fun send(x: Int, y: Int, buttons: Int, keys: Int, absolute: Boolean) {
        if (!stopped && !paused) input(handle,x,y,buttons,keys,absolute)
    }
    private fun notify(kind: Int, text: String) = ui.activity.runOnUiThread { ui.event(this, kind, text) }
    // Keeps the radio from sleeping between frames while the session runs.
    private fun holdWifi(): WifiManager.WifiLock? = runCatching {
        @Suppress("DEPRECATION")
        val mode = if (android.os.Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY
            else WifiManager.WIFI_MODE_FULL_HIGH_PERF
        ui.activity.applicationContext.getSystemService(WifiManager::class.java).createWifiLock(mode,"stream:session").apply {
            setReferenceCounted(false)
            acquire()
        }
    }.getOrNull()
    fun start(token: String, requireSaved: Boolean = false) = Thread {
        // The nearby search (empty address) is not a session.
        val wifi = if (ip.isNotEmpty()) holdWifi() else null
        try {
            if (!fixtureAudio && ip.isNotEmpty() && token.isNotEmpty() && !token.startsWith("pw:") && token.contains('.')) {
                invitationToSave = token
            }
            val credential = sessionCredential(token, requireSaved) { ui.vault.read(ip) }
            if (!stopped) {
                val picture = ui.picture()
                profile(handle,picture.width,picture.height,picture.fps,picture.kbps)
                runSession(handle,ip,credential)
            }
        } catch (_: Exception) {
            notify(8, "Falha ao acessar o registro deste computador.")
        } finally {
            runCatching { wifi?.release() }
            if (textExchange.requested) {
                textExchange.revoke()
                notify(13,"off")
            }
            videoEnded = true
            recording = false
            recorder?.join()
            decoderThread?.join()
            stopped = true
            runCatching { audio?.close(drain=fixtureAudio) }
            if (LOCAL_FIXTURES && fixtureAudio) android.util.Log.i("StreamAudio","Video=$videoCodec frames=$rendered queueDrops=${packets.dropped} peak=${packets.peak} waitMs=${packets.peakWaitMs} overflowMs=${packets.overflowAtMs} configureMs=$configureMs mode=$decoderMode requested=$preferLowLatency switches=$switches resumed=$framesAfterSwitch limit=$frameLimit limited=$limited waitingDrops=${packets.waitingDrops} rescuedKeys=${packets.rescuedKeys}")
            if (LOCAL_FIXTURES && fixtureAudio) android.util.Log.i("StreamAudio","Hidden video=$hiddenFrames pausedPCM=$mutedFrames resumedPCM=$resumedPCM")
            if (LOCAL_FIXTURES && fixtureAudio) android.util.Log.i("StreamAudio","Received PCM=$decodedFrames signal=$nonSilentFrames")
            ui.activity.runOnUiThread {
                try {
                    suspendCapture()
                    ui.event(this,0,"")
                } finally {
                    capture.close(::release)
                }
            }
        }
    }.start()

    fun event(kind: Int, data: ByteArray): Boolean {
        if (stopped) return false
        try {
            when (kind) {
                21 -> return runCatching {
                    val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_HEVC, 1280, 720)
                    format.setInteger(MediaFormat.KEY_PROFILE, MediaCodecInfo.CodecProfileLevel.HEVCProfileMain)
                    hevcDecoder(format) != null
                }.getOrDefault(false)
                12 -> return textExchange.requested
                13 -> {
                    textExchange.permission(data.decodeToString() == "on")
                    notify(13,"")
                }
                14 -> if (textExchange.receive(data)) notify(14,"")
                8,23 -> {
                    textExchange.revoke()
                    notify(kind,data.decodeToString())
                }
                15 -> return cameraAllowed
                16 -> return catalogAccess.requested
                19 -> {
                    catalogAccess.permission(data.decodeToString() == "on")
                    notify(19, if (catalogAccess.allowed) "on" else "off")
                }
                18 -> if (catalogAccess.allowed) notify(18, data.decodeToString())
                10 -> return voiceAllowed
                11 -> if (data.decodeToString()=="on") startMic() else notify(11,"off")
                3 -> return ui.vault.save(ip,data,pairing)
                4 -> {
                    invitationToSave?.let { invite ->
                        invitationToSave = null
                        if (ip.isNotEmpty() && ip !in ui.vault.hosts) {
                            runCatching { ui.vault.save(ip, invite.toByteArray(), pairing) }
                        }
                    }
                    textExchange.connect()
                    catalogAccess.connected()
                    if (listen && audio == null) audio=Playback(preferOboe = !LOCAL_FIXTURES || !fixtureAudio || !ui.fixtureAudioTrack)
                    notify(kind,data.decodeToString())
                }
                5 -> enqueue(data)
                6 -> if (listen) {
                    val playback = audio
                    val epoch = playback?.generation ?: 0L
                    if (LOCAL_FIXTURES && fixtureAudio) {
                        decodedFrames += data.size / 4
                        if (data.any { it.toInt()!=0 }) nonSilentFrames += data.size / 4
                        data.fill(0)
                    }
                    if (!audioEnabled || paused || playback?.submit(epoch,data) != true) {
                        mutedFrames += data.size/4
                    } else {
                        if (LOCAL_FIXTURES && fixtureAudio && hiddenFrames > 0) resumedPCM += data.size/4
                    }
                }
                25 -> {
                    RumbleParser.parse(data)?.let { cmd -> ui.activity.runOnUiThread { ui.rumble(this, cmd) } }
                    return true
                }
                else -> notify(kind,data.decodeToString())
            }
        } catch (_: Exception) {
            notify(8,"Falha ao iniciar o dispositivo de mídia ou salvar o registro.")
            cancel()
            return false
        }
        return true
    }
    private fun video(data: ByteArray, target: Output) {
        val decoder = codec ?: run {
            if (params.format(data) == null) return
            packets.configure { createDecoder({ requireNotNull(params.format(data)) },target.surface) }.also {
                bound = target
                if (recreate) { switches++; recreate = false }
            }
        }
        var slot = decoder.dequeueInputBuffer(5000)
        var retry = 0
        while (slot < 0 && !stopped) {
            drain(decoder)
            check(++retry <= 60)
            slot = decoder.dequeueInputBuffer(5000)
        }
        if (stopped) return
        decoder.getInputBuffer(slot)!!.apply { clear(); put(data) }
        val pts = frame++ * 16667
        decodeClock.submit(pts,System.nanoTime())
        decoder.queueInputBuffer(slot,0,data.size,pts,0)
        pending++
        drain(decoder)
    }
    // Goldfish reports HEVC support but stalls without producing any surfaces.
    private fun hevcDecoder(format: MediaFormat): String? =
        MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.firstOrNull { candidate ->
            !candidate.isEncoder && candidate.name != "c2.goldfish.hevc.decoder" &&
                candidate.supportedTypes.contains(MediaFormat.MIMETYPE_VIDEO_HEVC) &&
                runCatching { candidate.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_HEVC)
                    .isFormatSupported(format) }.getOrDefault(false)
        }?.name

    private fun createDecoder(newFormat: () -> MediaFormat, surface: Surface): MediaCodec {
        val start = System.nanoTime()
        val mime = if (params.hevc) MediaFormat.MIMETYPE_VIDEO_HEVC else MediaFormat.MIMETYPE_VIDEO_AVC
        val name = if (params.hevc) requireNotNull(hevcDecoder(newFormat())) else null
        fun allocate() = if (name == null) MediaCodec.createDecoderByType(mime)
            else MediaCodec.createByCodecName(name)
        fun startDecoder(decoder: MediaCodec, format: MediaFormat) {
            try {
                decoder.configure(format,surface,null,0)
                decoder.start()
            } catch (e: Exception) {
                runCatching { decoder.release() }
                throw e
            }
        }
        videoCodec = if (params.hevc) "HEVC" else "H.264"
        var decoder = allocate()
        val low = preferLowLatency && android.os.Build.VERSION.SDK_INT >= 30 &&
            runCatching { decoder.codecInfo.getCapabilitiesForType(mime)
                .isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency) }.getOrDefault(false)
        // A decoder that refuses the set loses one option at a time, in this order.
        var options = buildList {
            add(MediaFormat.KEY_PRIORITY to 0)
            if (low) add(MediaFormat.KEY_LOW_LATENCY to 1)
        }
        while (true) {
            // A new format each time: keys cannot be removed before API 29.
            val format = newFormat()
            options.forEach { (key,value) -> format.setInteger(key,value) }
            try {
                startDecoder(decoder,format)
                break
            } catch (e: Exception) {
                if (stopped || options.isEmpty()) throw e
                options = options.drop(1)
                decoder = allocate()
            }
        }
        decoderMode = when {
            low -> if (options.isEmpty()) "fallback" else "low"
            preferLowLatency -> "unsupported"
            else -> "normal"
        }
        android.util.Log.i("Stream","Decoder ${decoder.name} options=${options.joinToString { "${it.first}=${it.second}" }.ifEmpty { "none" }}")
        configureMs = (System.nanoTime()-start)/1_000_000L
        codec = decoder
        return decoder
    }
    // At normal EOF let delayed output reach the surface. Cancel always wins.
    private fun finishVideo(decoder: MediaCodec) {
        val deadline = System.nanoTime() + 200_000_000L
        while (!stopped && System.nanoTime() < deadline) {
            val slot = decoder.dequeueInputBuffer(5000)
            if (slot >= 0) {
                decoder.queueInputBuffer(slot,0,0,frame * 16667,MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                drain(decoder,deadline)
                return
            }
            drain(decoder)
        }
    }
    private fun drain(decoder: MediaCodec, deadline: Long = 0) {
        while (!stopped && (deadline == 0L || System.nanoTime() < deadline)) {
            val index = decoder.dequeueOutputBuffer(info,if (deadline == 0L) 0 else 5000)
            if (index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                val output = decoder.outputFormat
                notify(9, output.getInteger(MediaFormat.KEY_WIDTH).toString() + "x" + output.getInteger(MediaFormat.KEY_HEIGHT))
            } else if (index >= 0) {
                val frameAvailable = info.size > 0 && (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) == 0
                if (frameAvailable) decodeClock.elapsedMs(info.presentationTimeUs,System.nanoTime())?.let {
                    diagnostics.recordDecodeMs(it.coerceIn(0.0, 250.0))
                }
                if (frameAvailable && pending > 0) pending--
                if (paused && frameAvailable) hiddenFrames++
                val visible = frameAvailable && !paused && bound === output && bound?.surface?.isValid == true
                val render = visible && budget.present(frameLimit,System.nanoTime())
                if (visible && !render) limited++
                decoder.releaseOutputBuffer(index,render)
                if (render) {
                    rendered++
                    packets.started = true
                    if (switches > 0) framesAfterSwitch++
                    if (LOCAL_FIXTURES && fixtureAudio && rendered == 60) ui.activity.runOnUiThread { ui.testSurface(this) }
                }
                if ((info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) return
            } else if (deadline == 0L) return
        }
    }
}
