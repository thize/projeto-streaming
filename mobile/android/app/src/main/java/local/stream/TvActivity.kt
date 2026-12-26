package local.stream

import android.app.Activity
import android.app.ActivityManager
import android.app.AlertDialog
import android.graphics.Bitmap
import android.graphics.Color
import android.hardware.input.InputManager
import android.os.Build
import android.os.Bundle
import android.os.Debug
import android.os.PowerManager
import android.os.SystemClock
import android.os.VibrationEffect
import android.text.InputType
import android.view.*
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.compose.runtime.*
import androidx.compose.ui.platform.ComposeView
import androidx.core.content.edit
import local.stream.tv.*

/** The living room interface: everything is reachable with a D-pad, OK and Back. */
internal class TvActivity : ComponentActivity(), SessionHost, InputManager.InputDeviceListener {
    override val activity: Activity get() = this
    override val nextAccess = NextAccess()
    override val vault by lazy { Vault(this) }
    // Sound is muted by permission, not by dropping it, so the panel can turn it back on.
    override val listen = true
    override var lowLatency = true
        private set
    override val economy = false
    override var fixtureAudioTrack = false
        private set

    private val prefs by lazy { getSharedPreferences("settings", MODE_PRIVATE) }
    private val profiles by lazy { Profiles(getSharedPreferences("profiles", MODE_PRIVATE)) }
    private val small by lazy {
        val manager = getSystemService(ActivityManager::class.java)
        val memory = ActivityManager.MemoryInfo().also(manager::getMemoryInfo)
        smallDevice(manager.isLowRamDevice, memory.totalMem)
    }

    // Interface state.
    private var screen by mutableStateOf(TvScreen.HOME)
    private var saved by mutableStateOf(listOf<Computer>())
    private var found by mutableStateOf(listOf<String>())
    private var resumable by mutableStateOf<Computer?>(null)
    private var message by mutableStateOf("")
    private var searching by mutableStateOf(false)
    private var typed by mutableStateOf("")
    private var qr by mutableStateOf<Bitmap?>(null)
    private var qrUrl by mutableStateOf("")
    private var qrNote by mutableStateOf("")
    private var forgetting by mutableStateOf("")
    private var changes by mutableIntStateOf(0)
    private var address by mutableStateOf("")
    private var status by mutableStateOf("")
    private var code by mutableStateOf("")
    private var connected by mutableStateOf(false)
    private var panel by mutableStateOf(false)
    private var quality by mutableStateOf(false)
    private var info by mutableStateOf("")
    private var showInfo by mutableStateOf(false)
    private var notice by mutableStateOf("")

    private lateinit var root: FrameLayout
    private lateinit var overlay: ComposeView
    private var video: SurfaceView? = null
    private var worker: Worker? = null
    private var invite: InviteServer? = null
    private var dialog: AlertDialog? = null
    private var textReview: TextReviewDialog? = null
    private var sound: SessionSound? = null
    private var soundAllowed = false
    private var stopped = false
    private var foreground = false
    private val resume = SessionResume()
    private var pendingCredential = ""
    private var ratio = 16f / 9

    // Input state of the running session.
    private var x = 0
    private var y = 0
    private var buttons = 0
    private var desktop = false
    private var observing = false
    private val pointer = PointerMotion()
    private val ok = OkButton { pressed ->
        buttons = pressed
        sendPointer()
    }
    private val held = HeldKeys()
    private val scancodes = HeldScancodes()
    private val pads = GamepadSlots()
    private val combo = mutableSetOf<Int>()
    private val panelDown = mutableSetOf<Int>()
    private val arrows get() = prefs.getBoolean("tvArrows", false)

    private val openFromPad = Runnable { openPanel() }
    private val longPress = Runnable {
        ok.hold(SystemClock.uptimeMillis())
        if (ok.dragging) notice = "Arrastando. Mova com as setas e aperte OK para soltar."
    }
    private var beat = 0L
    private var statsAt = 0L
    private var statsFrames = 0
    private val tick = object : Runnable {
        override fun run() {
            val active = worker ?: return
            val now = SystemClock.uptimeMillis()
            if (accepting()) {
                val (dx, dy) = pointer.tick(now)
                if (dx != 0 || dy != 0) {
                    x += dx
                    y += dy
                    sendPointer()
                }
                // Held keys stay down on the computer only while this keeps reporting.
                if (now - beat >= 100) {
                    beat = now
                    active.alive(true)
                }
            }
            if (connected && now - statsAt >= 1000) report(active, now)
            root.postDelayed(this, 16)
        }
    }
    private var logged = 0

    private fun report(active: Worker, now: Long) {
        val fps = (active.rendered - statsFrames) * 1000.0 / (now - statsAt).coerceAtLeast(1)
        statsAt = now
        statsFrames = active.rendered
        if (showInfo) {
            val runtime = ActivityManager.MemoryInfo().also(getSystemService(ActivityManager::class.java)::getMemoryInfo)
            info = active.overlayMetrics().second +
                "\nMemória app ${Debug.getPss() / 1024} MB · livre ${runtime.availMem / 1048576} MB"
        }
        // Read by the soak script. No address or device name.
        if (++logged % 10 == 0) android.util.Log.i("StreamTv", "stats fps=%.1f frames=%d dropped=%d rtt=%s thermal=%d".format(
            java.util.Locale.ROOT, fps, active.rendered, active.droppedFrames, active.diagnostics.rtt ?: "-", thermal()))
    }

    private fun thermal() = if (Build.VERSION.SDK_INT >= 29)
        getSystemService(PowerManager::class.java).currentThermalStatus else -1

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        lowLatency = prefs.getBoolean("lowLatency", true)
        root = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }
        overlay = ComposeView(this).apply { setContent { TvTheme { Interface() } } }
        root.addView(overlay)
        setContentView(root)
        immersive()
        refresh()
        if (LOCAL_FIXTURES) localFixture()?.let { fixture ->
            fixtureAudioTrack = fixture.audioTrack
            lowLatency = fixture.lowLatency
            startSession(fixture.host, fixture.token, fixtureAudio = true)
            return
        }
        scan()
    }

    @Composable
    private fun Interface() {
        when (screen) {
            TvScreen.HOME -> HomeScreen(saved, found.filter { ip -> saved.none { it.ip == ip } }, resumable, message,
                searching, { ip, known, resuming -> connect(ip, known, resuming) },
                { forgetting = it; screen = TvScreen.FORGET }, ::openAdd,
                { screen = TvScreen.PREFERENCES }, ::scan, ::finish)
            TvScreen.ADD -> AddScreen(typed, qr, qrUrl, qrNote, ::typeAddress,
                { connect(typed, false, false) }, ::startInvite, ::goHome)
            TvScreen.PREFERENCES -> {
                changes
                SettingsScreen(preferenceList(), if (small)
                    "Este aparelho tem pouca memória: no máximo 1080p a 60 quadros, $SMALL_MBPS Mbps se a taxa for automática."
                    else "A qualidade vale a partir da próxima conexão.", ::goHome)
            }
            TvScreen.FORGET -> ForgetScreen(profiles[forgetting].title, {
                profiles.save(ComputerProfile(forgetting), false)
                vault.forget(forgetting)
                goHome()
            }, ::goHome)
            TvScreen.SESSION -> if (!connected) ConnectingOverlay(address, status, code) { disconnect() } else {
                VideoNotes(if (showInfo) info else "", notice)
                if (panel) {
                    changes
                    if (quality) SessionPanel("Qualidade", "", qualityList())
                    else SessionPanel("Sessão", status, panelList())
                }
            }
        }
    }

    // Preferences shared by the settings screen and the session panel.
    private fun change(block: android.content.SharedPreferences.Editor.() -> Unit) {
        prefs.edit(action = block)
        changes++
    }

    private fun toggle(title: String, key: String, fallback: Boolean, on: String = "ligado", off: String = "desligado",
        after: (Boolean) -> Unit = {}): Setting {
        val value = prefs.getBoolean(key, fallback)
        return Setting(title, if (value) on else off) {
            change { putBoolean(key, !value) }
            after(!value)
        }
    }

    private fun <T> cycle(title: String, choices: List<Pair<T, String>>, current: T, apply: (T) -> Unit): Setting {
        val index = choices.indexOfFirst { it.first == current }.coerceAtLeast(0)
        return Setting(title, choices[index].second) { apply(choices[(index + 1) % choices.size].first) }
    }

    private fun screenFps() = currentDisplay()?.supportedModes?.maxOfOrNull { it.refreshRate + 0.5f }?.toInt() ?: 60

    private fun qualityChoices(): List<Setting> {
        val chosen = Picture.fromSettings(prefs.all)
        val resolutions = listOfNotNull(Picture.AUTOMATIC to "Automática (Full HD)",
            (Picture.COMPUTER to "Do computador").takeIf { !small }, Picture.HD to "HD")
        val rates = listOfNotNull(30 to "30", 60 to "60", (120 to "120").takeIf { !small && screenFps() >= 120 })
        val bitrates = listOf(0 to "Automática") + Picture.RATES.map { it to "$it Mbps" }
        return listOf(
            cycle("Resolução", resolutions, chosen.resolution) { change { putString("videoResolution", it) } },
            cycle("Quadros por segundo", rates, chosen.fps) { change { putInt("videoFps", it) } },
            cycle("Taxa de vídeo", bitrates, chosen.mbps) { change { putInt("videoMbps", it) } })
    }

    private fun preferenceList() = qualityChoices() + listOf(
        toggle("Ouvir o computador", "sound", true),
        toggle("Baixa latência", "lowLatency", true) { lowLatency = it },
        toggle("Enviar texto pelo teclado", "tvText", true),
        toggle("Controle remoto na sessão", "tvArrows", false, "setas do teclado", "ponteiro"))

    private fun panelList(): List<Setting> {
        val source = worker
        return listOf(
            Setting("Continuar", "") { closePanel() },
            Setting("Teclado", if (source?.textExchange?.available() == true) "escrever no computador"
                else "indisponível nesta sessão") { writeText() },
            toggle("Controle remoto", "tvArrows", false, "setas do teclado", "ponteiro"),
            Setting("Qualidade", "") { quality = true },
            soundSetting(),
            Setting("Informações", if (showInfo) "visíveis" else "ocultas") {
                showInfo = !showInfo
                if (showInfo) worker?.let { info = it.overlayMetrics().second }
                changes++
            },
            Setting("Sair", "encerrar a sessão") { disconnect() })
    }

    // Another app may hold the sound of the TV: the same line asks for it back.
    private fun soundSetting(): Setting {
        if (prefs.getBoolean("sound", true) && worker?.hasSound == true && !soundAllowed)
            return Setting("Som", "em uso por outro app · retomar") { sound?.retry() }
        return toggle("Som", "sound", true) { if (it && !soundAllowed) sound?.retry() else worker?.sound(it && soundAllowed) }
    }

    private fun qualityList(): List<Setting> {
        val known = address in vault.hosts
        val apply = if (known) Setting("Aplicar", "reconecta agora") {
            val ip = address
            disconnect()
            connect(ip, true, false)
        } else Setting("Voltar", "vale na próxima conexão") { quality = false }
        return listOf(apply) + qualityChoices()
    }

    // Home.
    private fun refresh() {
        val hosts = vault.hosts
        val favorite = profiles.favorite
        saved = hosts.map { profiles[it] }
            .sortedWith(compareByDescending<ComputerProfile> { it.ip == favorite }.thenBy { it.title.lowercase() })
            .map {
                val state = if (it.ip in found) "Online" else "Salvo"
                Computer(it.ip, it.title, if (it.name.isEmpty()) state else "${it.ip} · $state")
            }
        resumable = resume.offered(hosts)?.let { Computer(it, profiles[it].title, "") }
    }

    private fun scan() {
        if (screen == TvScreen.SESSION) return
        worker?.cancel()
        message = ""
        found = emptyList()
        searching = true
        refresh()
        worker = Worker(this, "", null).also { it.start("") }
    }

    private fun goHome() {
        stopInvite()
        screen = TvScreen.HOME
        refresh()
    }

    // Adding a computer.
    private fun openAdd() {
        typed = ""
        screen = TvScreen.ADD
        startInvite()
    }

    private fun typeAddress() {
        val field = EditText(this).apply {
            hint = "192.168.1.10 ou fd12::10"
            setText(typed)
            setSingleLine()
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI or
                InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        }
        val prompt = AlertDialog.Builder(this).setTitle("Endereço IP do computador").setView(field)
            .setPositiveButton("OK") { _, _ -> typed = field.text.toString().trim() }
            .setNegativeButton("Cancelar", null).create()
        field.setOnEditorActionListener { _, action, event ->
            // A physical Enter is taken on the way down too, or it would move the focus to Cancelar.
            if (action != EditorInfo.IME_ACTION_DONE && event?.action != KeyEvent.ACTION_UP) return@setOnEditorActionListener true
            typed = field.text.toString().trim()
            prompt.dismiss()
            true
        }
        dialog = prompt
        prompt.show()
        field.requestFocus()
    }

    private val expireInvite = Runnable {
        stopInvite()
        qrNote = "O código expirou."
    }

    private fun startInvite() {
        stopInvite()
        val ip = AddressInvite.lanAddress()
        if (ip == null) {
            qrNote = "Sem rede local. Conecte a TV ao Wi-Fi ou ao cabo."
            return
        }
        val session = AddressInvite(
            expiresAt = System.currentTimeMillis() + AddressInvite.LIFETIME_MS,
            hosts = { setOf(ip, "127.0.0.1", "localhost") },
            accept = { value ->
                runOnUiThread {
                    if (screen != TvScreen.ADD) return@runOnUiThread
                    // An open address prompt would write its own text over this one.
                    dialog?.dismiss()
                    typed = value
                    root.removeCallbacks(expireInvite)
                    qr = null
                    qrNote = "Endereço recebido do celular. Confira e escolha Conectar."
                }
            })
        val server = runCatching { InviteServer(session) }.getOrNull()
        if (server == null) {
            qrNote = "Não foi possível abrir o endereço local."
            return
        }
        invite = server
        qrUrl = "http://$ip:${server.port}/"
        qr = qrBitmap("$qrUrl#${session.key}")
        qrNote = "Vale por 2 minutos e para um único envio, na mesma rede."
        root.postDelayed(expireInvite, AddressInvite.LIFETIME_MS)
    }

    private fun stopInvite() {
        root.removeCallbacks(expireInvite)
        // The submission closes the server only after its reply has left.
        invite?.close()
        invite = null
        qr = null
    }

    private fun qrBitmap(value: String): Bitmap {
        val size = 420
        val matrix = com.google.zxing.qrcode.QRCodeWriter().encode(value, com.google.zxing.BarcodeFormat.QR_CODE, size, size,
            mapOf(com.google.zxing.EncodeHintType.MARGIN to 3))
        val pixels = IntArray(size * size) { if (matrix[it % size, it / size]) Color.BLACK else Color.WHITE }
        return Bitmap.createBitmap(pixels, size, size, Bitmap.Config.RGB_565)
    }

    // Session.
    private fun connect(ip: String, known: Boolean, resuming: Boolean) {
        if (stopped || screen == TvScreen.SESSION || ip.isBlank()) return
        if (resuming && resume.offered(vault.hosts) != ip) {
            refresh()
            return
        }
        startSession(ip, "", requireSaved = known)
    }

    private fun startSession(ip: String, token: String, fixtureAudio: Boolean = false, requireSaved: Boolean = false) {
        stopInvite()
        worker?.cancel()
        worker = null
        searching = false
        resume.begin(ip, explicitCredential = fixtureAudio || token.isNotEmpty())
        pendingCredential = token
        address = ip
        status = "Aguarde."
        message = ""
        code = ""
        notice = ""
        info = ""
        connected = false
        panel = false
        desktop = false
        observing = false
        x = 0
        y = 0
        screen = TvScreen.SESSION
        nextAccess.clear()
        nextAccess.exchange = prefs.getBoolean("tvText", true)
        val view = SurfaceView(this)
        view.keepScreenOn = true
        video = view
        root.addView(view, 0, FrameLayout.LayoutParams(-1, -1, Gravity.CENTER))
        view.holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) {
                if (view !== video) return
                matchRate(holder.surface)
                val running = worker
                if (running != null) running.setSurface(holder.surface)
                else {
                    val credential = pendingCredential
                    pendingCredential = ""
                    worker = Worker(this@TvActivity, ip, holder.surface, fixtureAudio).also {
                        it.textExchange.pause(!foreground)
                        it.start(credential, requireSaved)
                    }
                    nextAccess.clear()
                    root.post(tick)
                }
            }
            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {}
            override fun surfaceDestroyed(holder: SurfaceHolder) {
                if (view !== video) return
                releaseInput()
                worker?.setSurface(null)
            }
        })
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        immersive()
    }

    private fun closeSession() {
        root.removeCallbacks(tick)
        root.removeCallbacks(openFromPad)
        textReview?.close()
        textReview = null
        sound?.close()
        sound = null
        video?.let { view ->
            video = null
            root.removeView(view)
        }
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        window.attributes = window.attributes.apply { preferredDisplayModeId = 0 }
        connected = false
        panel = false
        showInfo = false
    }

    private fun disconnect(background: Boolean = false) {
        if (screen != TvScreen.SESSION) return
        if (background) resume.interrupted(vault.hosts) else resume.clear()
        releaseInput()
        // Unplug while the worker still accepts input.
        for (snap in pads.releaseAll()) worker?.sendGamepad(snap)
        worker?.cancel()
        worker = null
        closeSession()
        goHome()
    }

    private fun resize() {
        val view = video ?: return
        val width = minOf(root.width, (root.height * ratio).toInt())
        if (width > 0) view.layoutParams = FrameLayout.LayoutParams(width, (width / ratio).toInt(), Gravity.CENTER)
    }

    @Suppress("DEPRECATION")
    private fun currentDisplay(): Display? = if (Build.VERSION.SDK_INT >= 30) display else windowManager.defaultDisplay

    private fun matchRate(surface: Surface) {
        val fps = picture().fps
        if (Build.VERSION.SDK_INT >= 30) surface.setFrameRate(fps.toFloat(), Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE)
        val screen = currentDisplay() ?: return
        fun Display.Mode.plain() = ScreenMode(modeId, physicalWidth, physicalHeight, refreshRate)
        window.attributes = window.attributes.apply {
            preferredDisplayModeId = preferredMode(screen.supportedModes.map { it.plain() }, screen.mode.plain(), fps)
        }
    }

    override fun picture() = tvPicture(Picture.fromSettings(prefs.all), small).request(false, screenFps())

    override fun frameLimit(): Int {
        val power = getSystemService(PowerManager::class.java)
        val active = worker ?: return FrameBudget.limit(false, power.isPowerSaveMode, thermal())
        val session = active.diagnostics
        val now = SystemClock.elapsedRealtime()
        session.power(now, thermal(), power.isPowerSaveMode)
        if (session.sampleDue(now)) session.sample(now, active.rendered, -1, false, null)
        return session.limit
    }

    override fun event(source: Worker, kind: Int, text: String) {
        if (worker !== source) return
        when (kind) {
            0 -> {
                worker = null
                if (source.ip.isEmpty()) {
                    searching = false
                } else {
                    resume.ended()
                    pads.releaseAll()
                    closeSession()
                    goHome()
                }
            }
            1 -> {
                found = (found + text).distinct().sorted()
                refresh()
            }
            2 -> code = text
            4, 22 -> {
                if (kind == 4) {
                    source.frameLimit = frameLimit()
                    resume.connected(source.ip, vault.hosts)
                    statsAt = SystemClock.uptimeMillis()
                    statsFrames = source.rendered
                    connected = true
                    code = ""
                    notice = "Menu, Play/Pause ou Voltar abrem o painel."
                    val hint = notice
                    root.postDelayed({ if (notice == hint) notice = "" }, 6000)
                    if (source.hasSound) sound = SessionSound(this) { allowed, _ ->
                        if (source === worker) {
                            soundAllowed = allowed
                            changes++
                            source.sound(allowed && prefs.getBoolean("sound", true))
                        }
                    }.also { it.start() }
                }
                releaseInput()
                observing = text == "Observador"
                desktop = text == "Desktop"
                if (observing) source.textExchange.revoke()
                status = text
                connectPads()
            }
            7 -> {
                source.frameLimit = frameLimit()
                source.diagnostics.rtt = text
            }
            20 -> source.diagnostics.bitrate.receive(text)
            24 -> source.announceRate(text)
            26 -> source.diagnostics.sound = text
            27 -> notice = if (text == "on") getString(R.string.capture_interrupted) else ""
            23 -> if (text == "retry") resume.interrupted(vault.hosts)
            8 -> {
                source.textExchange.revoke()
                if (source.ip.isNotEmpty()) resume.ended()
                message = if (source.ip.isNotEmpty() && resume.offered(vault.hosts) == source.ip)
                    "A conexão caiu. Confira a rede e tente novamente." else text
                status = message
            }
            13, 14 -> {
                textReview?.changed()
                changes++
                if (kind == 14) notice = "Chegou um texto do computador. Abra Teclado no painel."
            }
            9 -> {
                source.diagnostics.resolution = text.replace("x", "×")
                val (width, height) = text.split("x")
                ratio = width.toFloat() / height.toFloat()
                resize()
            }
        }
    }

    override fun rumble(source: Worker, cmd: RumbleCommand) {
        if (source !== worker || !accepting()) return
        val device = pads.deviceIdForSlot(cmd.slot)?.let(InputDevice::getDevice) ?: return
        @Suppress("DEPRECATION")
        val vibrator = if (Build.VERSION.SDK_INT >= 31) device.vibratorManager.defaultVibrator else device.vibrator
        val strength = RumbleParser.amplitude(cmd.left, cmd.right)
        runCatching {
            if (strength == 0 || cmd.durationMs <= 0) vibrator.cancel()
            else vibrator.vibrate(VibrationEffect.createOneShot(cmd.durationMs.coerceAtMost(RumbleParser.MAX_DURATION_MS), strength))
        }
    }

    override fun testSurface(source: Worker) {}

    // Panel and keyboard.
    private fun openPanel() {
        if (screen != TvScreen.SESSION || !connected || panel) return
        releaseInput()
        notice = ""
        quality = false
        panel = true
        overlay.requestFocus()
    }

    private fun closePanel() {
        panel = false
        quality = false
    }

    private fun writeText() {
        val source = worker ?: return
        if (!source.textExchange.available()) {
            Toast.makeText(this, "Permita a troca de texto no computador e ligue a opção em Preferências.",
                Toast.LENGTH_LONG).show()
            return
        }
        textReview?.close()
        textReview = TextReviewDialog(this, source,
            { source === worker && foreground && !stopped && !observing && source.textExchange.available() },
            { changes++ }).also { it.show() }
    }

    // Input.
    private fun accepting() = screen == TvScreen.SESSION && connected && !panel && !observing && hasWindowFocus()

    private fun sendPointer() {
        worker?.send(x, y, buttons, held.mask, false)
    }

    private fun releaseInput() {
        root.removeCallbacks(longPress)
        ok.cancel()
        pointer.clear()
        held.clear()
        combo.clear()
        root.removeCallbacks(openFromPad)
        val active = worker
        for (scan in scancodes.releaseAll()) active?.sendKeyScancode(scan, false)
        // Controllers stay plugged in on the computer: opening the panel is not unplugging.
        for (snap in pads.neutralizeAll()) active?.sendGamepad(snap)
        buttons = 0
        sendPointer()
        active?.alive(false)
    }

    private fun physical(event: KeyEvent, keyCode: Int, down: Boolean) {
        val scan = if (desktop) ScancodeMap.mapExtendedPhysicalKey(keyCode) else null
        if (scan != null) {
            scancodes.onKey(event.deviceId, keyCode, scan, down)?.let { (emit, pressed) ->
                worker?.sendKeyScancode(emit, pressed)
            }
            return
        }
        val mask = when (keyCode) {
            KeyEvent.KEYCODE_W, KeyEvent.KEYCODE_DPAD_UP -> 1
            KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_DPAD_LEFT -> 2
            KeyEvent.KEYCODE_S, KeyEvent.KEYCODE_DPAD_DOWN -> 4
            KeyEvent.KEYCODE_D, KeyEvent.KEYCODE_DPAD_RIGHT -> 8
            KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_ENTER -> 16
            KeyEvent.KEYCODE_E -> 32
            KeyEvent.KEYCODE_F -> 64
            else -> return
        }
        held.key(event.deviceId, keyCode, mask, down)
        sendPointer()
    }

    private fun direction(action: RemoteAction) = when (action) {
        RemoteAction.UP -> PointerMotion.UP
        RemoteAction.DOWN -> PointerMotion.DOWN
        RemoteAction.LEFT -> PointerMotion.LEFT
        else -> PointerMotion.RIGHT
    }

    private fun remote(event: KeyEvent, action: RemoteAction) {
        val down = event.action == KeyEvent.ACTION_DOWN
        val first = down && event.repeatCount == 0
        val now = SystemClock.uptimeMillis()
        when (action) {
            RemoteAction.PAGE_UP, RemoteAction.PAGE_DOWN, RemoteAction.FINE_UP, RemoteAction.FINE_DOWN ->
                if (down) worker?.sendScroll(action.wheel())
            RemoteAction.OK -> if (arrows) {
                if (first || !down) physical(event, KeyEvent.KEYCODE_ENTER, down)
            } else if (first) {
                if (ok.dragging) notice = ""
                ok.down(now)
                root.postDelayed(longPress, OkButton.LONG_MS)
            } else if (!down) {
                root.removeCallbacks(longPress)
                ok.up(now)
            }
            RemoteAction.UP, RemoteAction.DOWN, RemoteAction.LEFT, RemoteAction.RIGHT -> if (arrows) {
                if (first || !down) physical(event, event.keyCode, down)
            } else if (first) {
                pointer.press(direction(action), now)?.let { (dx, dy) ->
                    x += dx
                    y += dy
                    sendPointer()
                }
            } else if (!down) pointer.release(direction(action))
            else -> {}
        }
    }

    private fun gamepadButton(event: KeyEvent, keyCode: Int) {
        val down = event.action == KeyEvent.ACTION_DOWN
        if (down && event.repeatCount > 0) return
        if (keyCode == KeyEvent.KEYCODE_BUTTON_START || keyCode == KeyEvent.KEYCODE_BUTTON_SELECT) {
            if (down) combo.add(keyCode) else combo.remove(keyCode)
            root.removeCallbacks(openFromPad)
            if (combo.size == 2) root.postDelayed(openFromPad, 1000)
        }
        pads.onKey(event.deviceId, keyCode, down)?.let { worker?.sendGamepad(it) }
    }

    /** Returns true when the session took the key. */
    private fun sessionKey(event: KeyEvent): Boolean {
        val keyCode = event.keyCode
        val device = event.device
        val fromPad = event.isFromSource(InputDevice.SOURCE_GAMEPAD) || event.isFromSource(InputDevice.SOURCE_JOYSTICK)
        val keyboard = device != null && !device.isVirtual && !fromPad &&
            device.keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC && !device.supportsSource(InputDevice.SOURCE_DPAD)
        val action = remoteAction(keyCode)
        // Some pads report Select as Back.
        val padKey = if (fromPad && keyCode == KeyEvent.KEYCODE_BACK) KeyEvent.KEYCODE_BUTTON_SELECT else keyCode
        val pad = GamepadBridge.isGamepadButton(padKey) || (fromPad && GamepadBridge.isDpadKey(padKey))
        val wantsPanel = (!pad || panel) && (action == RemoteAction.PANEL || (action == RemoteAction.BACK && !keyboard))
        if (wantsPanel || (!connected && action == RemoteAction.BACK)) {
            // Acting on release keeps the other half of the press out of the panel.
            if (event.action == KeyEvent.ACTION_DOWN) panelDown.add(keyCode)
            else if (panelDown.remove(keyCode)) when {
                !connected -> if (action == RemoteAction.BACK) disconnect()
                !panel -> openPanel()
                quality -> quality = false
                else -> closePanel()
            }
            return true
        }
        if (!accepting()) return false
        if (event.action != KeyEvent.ACTION_DOWN && event.action != KeyEvent.ACTION_UP) return false
        when {
            pad -> gamepadButton(event, padKey)
            !keyboard && action != null -> remote(event, action)
            ScancodeMap.mapKeyCode(keyCode) != null -> if (event.repeatCount == 0) physical(event, keyCode,
                event.action == KeyEvent.ACTION_DOWN)
            else -> return false
        }
        return true
    }

    @android.annotation.SuppressLint("RestrictedApi") // Activity.dispatchKeyEvent is public API; lint sees the androidx override.
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (screen == TvScreen.SESSION) {
            if (sessionKey(event)) return true
        } else if (screen != TvScreen.HOME && (event.keyCode == KeyEvent.KEYCODE_BACK ||
                event.keyCode == KeyEvent.KEYCODE_BUTTON_B)) {
            if (event.action == KeyEvent.ACTION_DOWN) panelDown.add(event.keyCode)
            else if (panelDown.remove(event.keyCode)) goHome()
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (accepting() && event.isFromSource(InputDevice.SOURCE_JOYSTICK) && event.action == MotionEvent.ACTION_MOVE) {
            pads.onMotion(
                deviceId = event.deviceId,
                lx = event.getAxisValue(MotionEvent.AXIS_X),
                ly = event.getAxisValue(MotionEvent.AXIS_Y),
                rx = event.getAxisValue(MotionEvent.AXIS_Z),
                ry = event.getAxisValue(MotionEvent.AXIS_RZ),
                hatX = event.getAxisValue(MotionEvent.AXIS_HAT_X),
                hatY = event.getAxisValue(MotionEvent.AXIS_HAT_Y),
                lTrigger = event.getAxisValue(MotionEvent.AXIS_LTRIGGER),
                rTrigger = event.getAxisValue(MotionEvent.AXIS_RTRIGGER),
                brake = event.getAxisValue(MotionEvent.AXIS_BRAKE),
                gas = event.getAxisValue(MotionEvent.AXIS_GAS),
            )?.let { worker?.sendGamepad(it) }
            return true
        }
        return super.onGenericMotionEvent(event)
    }

    private fun connectPad(deviceId: Int) {
        val device = InputDevice.getDevice(deviceId) ?: return
        if (device.isVirtual || !device.supportsSource(InputDevice.SOURCE_JOYSTICK) ||
            device.getMotionRange(MotionEvent.AXIS_X, InputDevice.SOURCE_JOYSTICK) == null) return
        pads.connect(deviceId)?.let { worker?.sendGamepad(it) }
    }

    private fun connectPads() {
        if (accepting()) InputDevice.getDeviceIds().forEach(::connectPad)
    }

    private fun releaseDevice(deviceId: Int, snapshot: GamepadSnapshot?) {
        held.disconnect(deviceId)
        for (scan in scancodes.disconnect(deviceId)) worker?.sendKeyScancode(scan, false)
        snapshot?.let { worker?.sendGamepad(it) }
    }

    override fun onInputDeviceAdded(deviceId: Int) {
        if (accepting()) connectPad(deviceId)
    }
    override fun onInputDeviceChanged(deviceId: Int) = releaseDevice(deviceId, pads.neutralize(deviceId))
    override fun onInputDeviceRemoved(deviceId: Int) = releaseDevice(deviceId, pads.disconnect(deviceId))

    // Window and lifecycle.
    private fun immersive() {
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false)
            window.insetsController?.apply {
                systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                hide(WindowInsets.Type.systemBars())
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_FULLSCREEN or
                View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            immersive()
            connectPads()
        } else if (screen == TvScreen.SESSION) releaseInput()
    }

    override fun onStart() {
        stopped = false
        super.onStart()
        getSystemService(InputManager::class.java).registerInputDeviceListener(this, null)
    }

    override fun onResume() {
        super.onResume()
        foreground = true
        worker?.textExchange?.pause(false)
    }

    override fun onPause() {
        foreground = false
        worker?.textExchange?.pause(true)
        super.onPause()
    }

    override fun onStop() {
        stopped = true
        getSystemService(InputManager::class.java).unregisterInputDeviceListener(this)
        dialog?.dismiss()
        dialog = null
        if (screen == TvScreen.SESSION) disconnect(background = true)
        else {
            worker?.cancel()
            worker = null
            searching = false
            if (screen == TvScreen.ADD) goHome()
        }
        super.onStop()
    }

    override fun onRestart() {
        super.onRestart()
        if (screen == TvScreen.HOME) scan()
    }
}
