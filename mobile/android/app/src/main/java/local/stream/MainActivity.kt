package local.stream

import androidx.core.content.edit
import androidx.core.view.isVisible
import androidx.core.widget.doAfterTextChanged
import androidx.activity.result.contract.ActivityResultContracts

import android.annotation.SuppressLint
import android.app.*
import android.hardware.*
import android.hardware.input.InputManager
import android.os.Build
import android.os.Bundle
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.provider.Settings
import android.graphics.Color
import android.view.*
import android.widget.*
import android.text.InputType

internal class LocalFixture(
    val host: String, val token: String, val library: Boolean, val exchange: Boolean, val unplug: Boolean,
    val economy: Boolean, val lowLatency: Boolean, val audioTrack: Boolean, val replaceSurface: Boolean
)

internal class MainActivity : androidx.activity.ComponentActivity(), SensorEventListener, InputManager.InputDeviceListener, SessionHost {
    override val activity: Activity get() = this
    private val sensors by lazy { getSystemService(SensorManager::class.java) }
    private var gyro: Button? = null
    private var lastSample = 0L
    private var aiming = false
    private fun stopMotion() {
        if (aiming) sensors.unregisterListener(this)
        aiming = false
        gyro?.setText(R.string.gyro)
        lastSample = 0L
    }
    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}
    override fun onSensorChanged(event: SensorEvent) {
        if (!aiming || absolute || !hasWindowFocus() || surface == null) return
        val dt = (event.timestamp-lastSample).coerceIn(0L,60000000L)/1e9f
        if (lastSample != 0L && dt > 0) {
            x -= (event.values[1]*dt*600).toInt().coerceIn(-96,96)
            y -= (event.values[0]*dt*600).toInt().coerceIn(-96,96)
            worker?.send(x,y,buttons,keys,false)
        }
        lastSample = event.timestamp
    }
    override fun onGenericMotionEvent(e: MotionEvent): Boolean {
        if (surface!=null && !paused && !observing && hasWindowFocus() && e.isFromSource(InputDevice.SOURCE_JOYSTICK) && e.action==MotionEvent.ACTION_MOVE) {
            gamepadSlots.onMotion(
                deviceId = e.deviceId,
                lx = e.getAxisValue(MotionEvent.AXIS_X),
                ly = e.getAxisValue(MotionEvent.AXIS_Y),
                rx = e.getAxisValue(MotionEvent.AXIS_Z),
                ry = e.getAxisValue(MotionEvent.AXIS_RZ),
                hatX = e.getAxisValue(MotionEvent.AXIS_HAT_X),
                hatY = e.getAxisValue(MotionEvent.AXIS_HAT_Y),
                lTrigger = e.getAxisValue(MotionEvent.AXIS_LTRIGGER),
                rTrigger = e.getAxisValue(MotionEvent.AXIS_RTRIGGER),
                brake = e.getAxisValue(MotionEvent.AXIS_BRAKE),
                gas = e.getAxisValue(MotionEvent.AXIS_GAS),
            )?.let { worker?.sendGamepad(it) }
            return true
        }
        return super.onGenericMotionEvent(e)
    }
    private val profiles by lazy { Profiles(getSharedPreferences("profiles", MODE_PRIVATE)) }
    override val vault by lazy { Vault(this) }
    private val prefs by lazy { getSharedPreferences("settings", MODE_PRIVATE) }
    private external fun wake(mac: String): Boolean
    private var keyBar: LinearLayout? = null
    private var gamepadToggle: Button? = null
    private var overlayToggle: Button? = null
    private var gamepadStrip: LinearLayout? = null
    private var desktopSession = false
    private var observing = false
    private var paused = false
    private var fixtureUnplug = false
    override var fixtureAudioTrack = false
        private set
    private var fixtureReplaceSurface = false
    private var pauseButton: Button? = null
    private var resumeAudio: Button? = null
    private var sound: SessionSound? = null
    override var lowLatency = true
    override var economy = false
    private var diagnosticsPanel: TextView? = null
    private var captureNotice: TextView? = null
    private var lastReport: String? = null
    private var measureNext = false
    private val saveReport = registerForActivityResult(ActivityResultContracts.CreateDocument("text/csv")) { uri ->
        val data = lastReport
        if (uri != null && data != null) {
            val context = applicationContext
            Thread {
                val ok = runCatching {
                    checkNotNull(context.contentResolver.openOutputStream(uri, "wt")).use {
                        it.write(data.toByteArray())
                    }
                }.isSuccess
                runOnUiThread {
                    Toast.makeText(context, if (ok) "Diagnóstico salvo" else "Não foi possível salvar o diagnóstico", Toast.LENGTH_LONG).show()
                }
            }.start()
        }
    }

    private fun brightness(): Int? = runCatching {
        val settings = contentResolver
        val mode = Settings.System.getInt(settings, Settings.System.SCREEN_BRIGHTNESS_MODE)
        if (mode != Settings.System.SCREEN_BRIGHTNESS_MODE_MANUAL) return@runCatching null
        Settings.System.getInt(settings, Settings.System.SCREEN_BRIGHTNESS)
            .takeIf { it in 0..255 }?.let { (it * 100 + 127) / 255 }
    }.getOrNull()

    private fun screenFps() = getSystemService(android.hardware.display.DisplayManager::class.java)
        .getDisplay(Display.DEFAULT_DISPLAY)?.supportedModes?.maxOfOrNull { it.refreshRate + 0.5f }?.toInt() ?: 60

    override fun picture() = Picture.fromSettings(prefs.all).request(economy, screenFps())

    override fun frameLimit() = frameLimit(null)
    private fun frameLimit(source: Worker?, finalSample: Boolean = false): Int {
        val power = getSystemService(android.os.PowerManager::class.java)
        val heat = if (android.os.Build.VERSION.SDK_INT >= 29) power.currentThermalStatus else -1
        if (source == null) return FrameBudget.limit(economy,power.isPowerSaveMode,heat)
        val session = source.diagnostics
        val now = android.os.SystemClock.elapsedRealtime()
        session.power(now, heat, power.isPowerSaveMode)
        if (finalSample || session.sampleDue(now)) {
            val battery = getSystemService(android.os.BatteryManager::class.java)
            val capacity = battery.getIntProperty(android.os.BatteryManager.BATTERY_PROPERTY_CAPACITY)
            session.sample(now, source.rendered, capacity, battery.isCharging, if (session.recording) brightness() else null)
        }
        return session.limit
    }

    private fun finishReport(source: Worker) {
        if (!source.diagnostics.recording) return
        frameLimit(source, finalSample = true)
        lastReport = source.diagnostics.export()
    }
    override var listen = true
    private var cameraButton: Button? = null
    private var textReview: TextReviewDialog? = null
    private var activityForeground = false
    private var textButton: Button? = null
    private var appsButton: Button? = null
    private var catalog: CatalogDialog? = null
    private var dialog: Dialog? = null
    private var accessPrompt: AlertDialog? = null
    private var clearAccess: (() -> Unit)? = null
    private var pendingCredential = ""
    private var stopped = false
    override val nextAccess = NextAccess()
    private val permissionRequest = nextAccess.request
    private fun closeAccess() {
        val prompt = accessPrompt
        accessPrompt = null
        clearAccess?.invoke()
        clearAccess = null
        prompt?.dismiss()
    }
    private val keyNames = listOf("W","A","S","D","␣","E","F")
    private fun defaults() = PlaybackPreferences.fromSettings(prefs.all)
    private fun order() = defaults().order.map { it.digitToInt() }
    private fun preferences() {
        val code = defaults().code
        val field = EditText(this).apply { hint = "Cole aqui outro código" }
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(label(code).apply { setTextIsSelectable(true) })
            addView(field)
        }
        AlertDialog.Builder(this).setTitle("Ajustes entre aparelhos")
            .setMessage("O código contém só áudio, modo do ponteiro e ordem dos botões.")
            .setView(box).setPositiveButton("Aplicar") { _,_ ->
                val imported = PlaybackPreferences.parse(field.text.toString().trim())
                if (imported == null) {
                    Toast.makeText(this,"Código inválido",Toast.LENGTH_SHORT).show()
                } else {
                    prefs.edit {
                        putBoolean("sound", imported.sound)
                        putBoolean("direct", imported.direct)
                        putString("order", imported.order)
                    }
                    home()
                }
            }.setNeutralButton("Compartilhar") { _,_ ->
                val intent = android.content.Intent(android.content.Intent.ACTION_SEND).apply {
                    type = "text/plain"
                    putExtra(android.content.Intent.EXTRA_TEXT,code)
                }
                startActivity(android.content.Intent.createChooser(intent,"Compartilhar ajustes"))
            }.setNegativeButton("Fechar",null).show()
    }
    private fun editKeys() {
        val keys = order().toMutableList()
        val labels = keys.map { keyNames[it] }.toTypedArray()
        AlertDialog.Builder(this).setTitle("Mover para a primeira posição")
            .setItems(labels) { _,i ->
                val key = keys.removeAt(i)
                keys.add(0,key)
                prefs.edit { putString("order",keys.joinToString("")) }
            }.setNeutralButton("Restaurar") { _,_ -> prefs.edit { remove("order") } }
            .setNegativeButton("Cancelar",null).show()
    }
    private fun closeText() {
        textReview?.close()
        textReview = null
    }

    private fun canReview(source: Worker) = source === worker && activityForeground && !stopped &&
        !paused && !observing && source.textExchange.available()

    private fun refreshText() {
        val source = worker
        if (source == null || !canReview(source)) {
            closeText()
            textButton?.visibility = View.GONE
            return
        }
        textButton?.apply {
            visibility = View.VISIBLE
            setText(if (source.textExchange.unread()) R.string.text_inbox else R.string.text_action)
        }
        textReview?.changed()
    }

    private fun review() {
        val current = worker ?: return
        if (!canReview(current)) return
        resetInput()
        current.send(x,y,0,0,absolute)
        closeText()
        textReview = TextReviewDialog(this,current,{ canReview(current) },::refreshText).also { it.show() }
    }

    private var micButton: Button? = null
    private var absolute = true
    private val found = sortedSetOf<String>()
    private var worker: Worker? = null
    private val resume = SessionResume()
    private lateinit var root: LinearLayout
    private lateinit var list: LinearLayout
    private lateinit var status: TextView
    private var surface: SurfaceView? = null
    private var ratio = 16f/9
    private var message = ""
    private var x = 0
    private var y = 0
    private val held = HeldKeys()
    private val heldScancodes = HeldScancodes()
    private val gamepadSlots = GamepadSlots()
    private var activeVibrator: Vibrator? = null
    private val stopRumbleTask = Runnable { stopRumble() }
    private val keys get() = held.mask
    private var pointerActive = false
    private var touchpad: RemoteTouchpad? = null
    private fun stopRumble() {
        if (::root.isInitialized) root.removeCallbacks(stopRumbleTask)
        runCatching { activeVibrator?.cancel() }
        activeVibrator = null
    }
    private fun vibratorForSlot(slot: Int): Vibrator? {
        val deviceId = gamepadSlots.deviceIdForSlot(slot)
        if (deviceId != null && deviceId != GamepadBridge.VIRTUAL_DEVICE_ID) {
            val device = InputDevice.getDevice(deviceId)
            val deviceVibrator = if (Build.VERSION.SDK_INT >= 31) {
                device?.vibratorManager?.defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                device?.vibrator
            }
            if (deviceVibrator != null && deviceVibrator.hasVibrator()) return deviceVibrator
        }
        return if (Build.VERSION.SDK_INT >= 31) {
            getSystemService(VibratorManager::class.java)?.defaultVibrator?.takeIf { it.hasVibrator() }
        } else {
            @Suppress("DEPRECATION")
            getSystemService(Vibrator::class.java)?.takeIf { it.hasVibrator() }
        }
    }
    override fun rumble(source: Worker, cmd: RumbleCommand) {
        if (source !== worker || surface == null || paused || observing || !hasWindowFocus()) return
        val amp = RumbleParser.amplitude(cmd.left, cmd.right)
        if (amp == 0 || cmd.durationMs <= 0L) {
            stopRumble()
            return
        }
        val vibrator = vibratorForSlot(cmd.slot) ?: return
        if (activeVibrator != null && activeVibrator !== vibrator) stopRumble()
        activeVibrator = vibrator
        val duration = cmd.durationMs.coerceIn(1L, RumbleParser.MAX_DURATION_MS)
        root.removeCallbacks(stopRumbleTask)
        runCatching {
            vibrator.vibrate(VibrationEffect.createOneShot(duration, amp))
            root.postDelayed(stopRumbleTask, duration)
        }
    }
    private fun resetInput() {
        stopMotion()
        stopRumble()
        held.clear()
        val active = worker
        for (sc in heldScancodes.releaseAll()) active?.sendKeyScancode(sc, false)
        // Controllers stay plugged in on the computer: losing focus is not unplugging.
        for (snap in gamepadSlots.neutralizeAll()) active?.sendGamepad(snap)
        active?.alive(false)
        buttons = 0
        pointerActive = false
        touchpad?.cancel()
        keyBar?.let { bar ->
            for (index in 0 until bar.childCount) bar.getChildAt(index).isPressed = false
        }
        gamepadStrip?.let { strip ->
            for (index in 0 until strip.childCount) strip.getChildAt(index).isPressed = false
        }
    }
    // Runs on the UI thread on purpose: a frozen screen must stop holding keys.
    private val heartbeat = object : Runnable {
        override fun run() {
            val active = worker ?: return
            if (surface != null && !paused && !observing && hasWindowFocus()) active.alive(true)
            root.postDelayed(this, 100)
        }
    }
    private fun releasePads() {
        for (snap in gamepadSlots.releaseAll()) worker?.sendGamepad(snap)
    }
    private fun connectPad(deviceId: Int) {
        val device = InputDevice.getDevice(deviceId) ?: return
        // Some built-in sensors claim to be gamepads. Without sticks, wait for the first press.
        if (device.isVirtual || !device.supportsSource(InputDevice.SOURCE_JOYSTICK) ||
            device.getMotionRange(MotionEvent.AXIS_X, InputDevice.SOURCE_JOYSTICK) == null) return
        gamepadSlots.connect(deviceId)?.let { worker?.sendGamepad(it) }
    }
    private fun connectPads() {
        if (surface != null && !paused && !observing && hasWindowFocus())
            InputDevice.getDeviceIds().forEach(::connectPad)
    }
    private fun showGamepadStrip(show: Boolean) {
        val strip = gamepadStrip ?: return
        strip.isVisible = show
        val snap = if (show) {
            gamepadSlots.connect(GamepadBridge.VIRTUAL_DEVICE_ID)
        } else {
            for (index in 0 until strip.childCount) strip.getChildAt(index).isPressed = false
            gamepadSlots.disconnect(GamepadBridge.VIRTUAL_DEVICE_ID)
        }
        snap?.let { worker?.sendGamepad(it) }
    }
    override fun onStart() {
        stopped = false
        super.onStart()
        getSystemService(InputManager::class.java).registerInputDeviceListener(this,null)
    }
    override fun onInputDeviceAdded(deviceId: Int) {
        if (surface != null && !paused && !observing && hasWindowFocus()) connectPad(deviceId)
    }
    override fun onInputDeviceChanged(deviceId: Int) =
        releaseDevice(deviceId, gamepadSlots.neutralize(deviceId))
    override fun onInputDeviceRemoved(deviceId: Int) =
        releaseDevice(deviceId, gamepadSlots.disconnect(deviceId))
    private fun releaseDevice(deviceId: Int, pad: GamepadSnapshot?) {
        held.disconnect(deviceId)
        val releasedScans = heldScancodes.disconnect(deviceId)
        if (pad != null) {
            stopRumble()
            // Sent without focus too: the controller is still attached on the computer.
            worker?.sendGamepad(pad)
        }
        if (surface != null && !paused && !observing && hasWindowFocus()) {
            worker?.send(x,y,buttons,keys,absolute)
            for (sc in releasedScans) worker?.sendKeyScancode(sc, false)
        }
    }
    private var buttons = 0
    private fun dp(i: Int) = (i * resources.displayMetrics.density).toInt()
    private fun label(s: String, size: Float = 16f) = TextView(this).apply {
        text = s; textSize = size; setPadding(dp(8),dp(10),dp(8),dp(10))
    }
    private fun action(s: String, block: () -> Unit) = Button(this).apply {
        text = s; isAllCaps = false; setOnClickListener { block() }
    }
    private fun bars(light: Boolean) {
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            window.insetsController?.setSystemBarsAppearance(if (light) mask else 0,mask)
        }
    }

    private fun heading(title:String,size:Float) = label(title,size).apply {
        setTextColor(Color.rgb(23,31,49))
        setTypeface(null,android.graphics.Typeface.BOLD)
        setPadding(0,dp(16),0,dp(12))
    }

    private fun homeAction(title:String,primary:Boolean=false,block:()->Unit) = action(title,block).apply {
        val shape=android.graphics.drawable.GradientDrawable().apply {
            cornerRadius=dp(14).toFloat()
            setColor(if(primary) Color.rgb(21,89,192) else Color.WHITE)
        }
        stateListAnimator=null
        background=android.graphics.drawable.RippleDrawable(
            android.content.res.ColorStateList.valueOf(0x29185BC0),shape,null)
        minHeight=dp(50)
        setPadding(dp(12),dp(10),dp(12),dp(10))
        setTextColor(if(primary) Color.WHITE else Color.rgb(21,75,160))
        textSize=16f
        layoutParams=LinearLayout.LayoutParams(-1,-2).apply { bottomMargin=dp(6) }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Fire OS and some TV launchers also list the phone entry: the TV interface takes over there.
        if (local.stream.tv.isTelevision(packageManager)) {
            startActivity(android.content.Intent(this, TvActivity::class.java))
            finish()
            return
        }
        economy = prefs.getBoolean("economy",false)
        lowLatency = prefs.getBoolean("lowLatency",true)
        val playback = defaults()
        listen = playback.sound
        absolute = playback.direct
        root = object: LinearLayout(this@MainActivity) {
            override fun dispatchKeyEvent(event:KeyEvent):Boolean =
                sendKey(event) || super.dispatchKeyEvent(event)
        }.apply {
            orientation = LinearLayout.VERTICAL
            setOnApplyWindowInsetsListener { v, i ->
                if (android.os.Build.VERSION.SDK_INT>=30) {
                    val edges = i.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime())
                    v.setPadding(edges.left,edges.top,edges.right,edges.bottom)
                } else {
                    @Suppress("DEPRECATION")
                    v.setPadding(i.systemWindowInsetLeft,i.systemWindowInsetTop,i.systemWindowInsetRight,i.systemWindowInsetBottom)
                }
                i
            }
        }
        setContentView(root)
        home()
        if (LOCAL_FIXTURES) localFixture()?.let { fixture ->
            fixtureUnplug = fixture.unplug
            fixtureAudioTrack = fixture.audioTrack
            fixtureReplaceSurface = fixture.replaceSurface
            economy = fixture.economy
            lowLatency = fixture.lowLatency
            nextAccess.library = fixture.library
            nextAccess.exchange = fixture.exchange
            startConnection(fixture.host, fixture.token, fixtureAudio = true)
            return
        }
        scan()
    }
    private fun home() {
        closeAccess()
        pendingCredential = ""
        val playback = defaults()
        listen = playback.sound
        absolute = playback.direct
        sound?.close()
        sound = null
        paused = false
        pauseButton = null
        resumeAudio = null
        resetInput(); gyro = null
        releasePads()
        diagnosticsPanel = null
        captureNotice = null
        surface = null
        touchpad = null
        dialog?.dismiss(); dialog = null
        catalog?.dispose(); catalog = null
        closeText()
        cameraButton = null; textButton = null; appsButton = null
        keyBar = null; gamepadToggle = null; gamepadStrip = null; desktopSession = false; observing = false
        micButton = null
        root.removeAllViews()
        bars(true)
        root.setBackgroundColor(Color.rgb(244,246,250))
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL; setPadding(dp(15),dp(15),dp(15),dp(15))
        }
        root.addView(ScrollView(this).apply { addView(content) })
        content.addView(heading("Computadores",29f))
        fun currentHome() = !stopped && content.isAttachedToWindow && surface == null
        val summary = label("",14f).apply {
            setTextColor(Color.rgb(23,31,49))
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        val disable = homeAction("Desligar todos os acessos") {
            if (currentHome()) {
                nextAccess.clear()
                home()
            }
        }
        content.addView(summary)
        content.addView(disable)
        fun showAccess() {
            val names = nextAccess.summary()
            summary.text = if (names.isEmpty()) "" else "Na próxima conexão — $names"
            summary.visibility = if (names.isEmpty()) View.GONE else View.VISIBLE
            disable.visibility = summary.visibility
        }
        showAccess()
        content.addView(LinearLayout(this).apply {
            addView(homeAction("Buscar na rede",true) { scan() },LinearLayout.LayoutParams(0,-2,1f))
            addView(homeAction("Adicionar por IP") { add() },LinearLayout.LayoutParams(0,-2,1f).apply { marginStart=dp(8) })
        })
        status = label(message.ifEmpty { if(found.isEmpty() && vault.hosts.isEmpty()) "Ative o compartilhamento no computador e busque na mesma rede Wi-Fi." else "Rede local" },14f).apply { setTextColor(Color.rgb(66,80,103)) }
        content.addView(status)
        list = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        content.addView(list)
        content.addView(heading("Ajustes",21f))
        if (lastReport == null) {
            content.addView(CheckBox(this).apply {
                setText(R.string.measure_next)
                isChecked = measureNext
                setOnCheckedChangeListener { _, checked -> measureNext = checked }
            })
        } else {
            content.addView(homeAction("Salvar diagnóstico medido (CSV)") {
                runCatching { saveReport.launch("stream-android.csv") }.onFailure {
                    Toast.makeText(this, "Seletor de arquivos indisponível", Toast.LENGTH_LONG).show()
                }
            })
            content.addView(homeAction("Descartar medição") {
                AlertDialog.Builder(this).setMessage("Descartar o diagnóstico em memória e liberar uma nova medição?")
                    .setPositiveButton("Descartar") { _, _ ->
                        lastReport = null
                        home()
                    }.setNegativeButton("Cancelar",null).show()
            })
        }
        content.addView(homeAction("Acordar computador") {
            val address = EditText(this).apply { hint = "02:11:22:33:44:55" }
            AlertDialog.Builder(this).setTitle("Wake-on-LAN").setMessage("Endereço MAC da placa de rede").setView(address)
                .setPositiveButton("Enviar") { _,_ ->
                    val mac = address.text.toString().trim()
                    Thread {
                        val ok = wake(mac)
                        runOnUiThread { Toast.makeText(this,if (ok) "Pedido enviado" else "Confira o endereço MAC e a rede",Toast.LENGTH_LONG).show() }
                    }.start()
                }.setNegativeButton("Cancelar",null).show()
        })
        content.addView(homeAction("Ajustes entre aparelhos") { preferences() })
        content.addView(homeAction("Ordenar controles") { editKeys() })
        content.addView(androidx.compose.ui.platform.ComposeView(this).apply {
            setContent {
                SessionOptions(
                    listen, absolute, nextAccess.camera, nextAccess.library, nextAccess.exchange, nextAccess.microphone, lowLatency,
                    picture = Picture.fromSettings(prefs.all), screenFps = screenFps(),
                    onPicture = { prefs.edit {
                        putString("videoResolution",it.resolution)
                        putInt("videoFps",it.fps)
                        putInt("videoMbps",it.mbps)
                    } },
                    economy = economy,
                    onEconomy = { economy=it; prefs.edit { putBoolean("economy",it) } },
                    onLowLatency = { lowLatency=it; prefs.edit { putBoolean("lowLatency",it) } },
                    onSound = { listen=it; prefs.edit { putBoolean("sound",it) } },
                    onDirect = { absolute=it; prefs.edit { putBoolean("direct",it) } },
                    onCamera = { allow ->
                        if (currentHome()) nextAccess.camera=allow && permitted(android.Manifest.permission.CAMERA,cameraRequest)
                        if (currentHome()) showAccess()
                        nextAccess.camera
                    },
                    onLibrary = { if (currentHome()) { nextAccess.library=it; showAccess() } },
                    onText = { if (currentHome()) { nextAccess.exchange=it; showAccess() } },
                    onMic = { allow ->
                        if (currentHome()) nextAccess.microphone=allow && permitted(android.Manifest.permission.RECORD_AUDIO,microphoneRequest)
                        if (currentHome()) showAccess()
                        nextAccess.microphone
                    }
                )
            }
        })
        refresh()
    }
    private val cameraRequest = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        if (!permissionRequest.consume(android.Manifest.permission.CAMERA)) return@registerForActivityResult
        if (surface == null) {
            nextAccess.camera = allowed
            message = if (allowed) "" else "Acesso à câmera negado."
            home()
        }
    }
    private val microphoneRequest = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        if (!permissionRequest.consume(android.Manifest.permission.RECORD_AUDIO)) return@registerForActivityResult
        if (surface == null) {
            nextAccess.microphone = allowed
            message = if (allowed) "" else "Acesso ao microfone negado."
            home()
        }
    }
    private fun permitted(permission:String, request:androidx.activity.result.ActivityResultLauncher<String>):Boolean {
        if (checkSelfPermission(permission)==android.content.pm.PackageManager.PERMISSION_GRANTED) return true
        if (stopped || !permissionRequest.begin(permission)) return false
        request.launch(permission)
        return false
    }
    private fun editProfile(ip: String) {
        val profile = profiles[ip]
        val form = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(22),dp(8),dp(22),dp(12))
        }
        val alias = EditText(this).apply {
            hint = "Nome do computador"
            setSingleLine()
            filters = arrayOf(android.text.InputFilter.LengthFilter(96))
            setText(profile.name)
        }
        form.addView(label(ip))
        form.addView(alias)
        val pin = CheckBox(this).apply { setText(R.string.favorite_computer); isChecked = profiles.favorite == ip }
        form.addView(pin)
        fun choice(title: String, current: Boolean?, yes: String, no: String): Spinner {
            val selector = Spinner(this).apply {
                id = View.generateViewId()
                adapter = ArrayAdapter(this@MainActivity,android.R.layout.simple_spinner_dropdown_item,
                    listOf("Usar ajuste geral",yes,no))
                setSelection(when (current) { null -> 0; true -> 1; false -> 2 })
                minimumHeight = dp(48)
            }
            form.addView(label(title).apply { labelFor = selector.id })
            form.addView(selector)
            return selector
        }
        fun Spinner.choice() = when (selectedItemPosition) { 1 -> true; 2 -> false; else -> null }
        val audio = choice("Som", profile.sound,"Com som","Sem som")
        val pointer = choice("Ponteiro", profile.direct,"Toque direto","Touchpad")
        AlertDialog.Builder(this).setTitle("Perfil do computador")
            .setView(ScrollView(this).apply { addView(form) })
            .setPositiveButton("Salvar") { _,_ ->
                if (ip in vault.hosts) profiles.save(ComputerProfile(ip,alias.text.toString(),
                    audio.choice(),pointer.choice()),pin.isChecked)
                refresh()
            }.setNegativeButton("Cancelar",null)
            .setNeutralButton("Esquecer") { _,_ ->
                AlertDialog.Builder(this).setMessage("Apagar o vínculo e o perfil de $ip deste aparelho?")
                    .setPositiveButton("Esquecer") { _,_ ->
                        profiles.save(ComputerProfile(ip),false)
                        vault.forget(ip)
                        refresh()
                    }.setNegativeButton("Cancelar",null).show()
            }.show()
    }
    private fun refresh() {
        list.removeAllViews()
        val saved = vault.hosts
        resume.offered(saved)?.let { ip ->
            list.addView(homeAction("Retomar · ${profiles[ip].title}", true) {
                if (resume.offered(vault.hosts) == ip) {
                    connect(ip, "", requireSaved = true, resuming = true)
                } else refresh()
            })
            list.addView(homeAction("Dispensar") { resume.clear(); refresh() })
        }
        val favorite = profiles.favorite
        val registered = saved.map { profiles[it] }.sortedWith(
            compareByDescending<ComputerProfile> { it.ip == favorite }.thenBy { it.title.lowercase() })
        if (registered.isNotEmpty()) {
            list.addView(heading("Meus computadores", 17f))
        }
        for (p in registered) {
            val row = LinearLayout(this)
            val state = if (p.ip in found) "● Online" else "Salvo"
            val title = (if (p.ip == favorite) "★ " else "") + p.title +
                (if (p.name.isEmpty()) " · $state" else "\n${p.ip} · $state")
            row.addView(homeAction(title) { connect(p.ip,"", requireSaved = true) },LinearLayout.LayoutParams(0,-2,1f))
            row.addView(homeAction("Perfil") { editProfile(p.ip) }.apply {
                contentDescription = "Perfil de ${p.title}"
            },LinearLayout.LayoutParams(-2,-2).apply { marginStart = dp(8) })
            list.addView(row,LinearLayout.LayoutParams(-1,-2).apply { bottomMargin = dp(6) })
        }
        val unseen = found - saved
        if (unseen.isNotEmpty() && registered.isNotEmpty()) {
            list.addView(heading("Encontrados na rede", 17f))
        }
        for (ip in unseen) list.addView(homeAction("$ip · Pedir acesso") { connect(ip,"") })
    }
    private fun add() {
        if (stopped || accessPrompt != null) return
        val ip = EditText(this).apply {
            id = View.generateViewId()
            hint = "192.168.1.10 ou fd12::10"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        val guest = CheckBox(this).apply { setText(R.string.password_access); minHeight = dp(48) }
        val invite = CheckBox(this).apply { setText(R.string.invitation_access); minHeight = dp(48) }
        val secret = FrameLayout(this)
        val help = label("",14f).apply { accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
        val fields = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(label(getString(R.string.local_address),14f).apply { labelFor = ip.id })
            addView(ip); addView(guest); addView(invite); addView(secret); addView(help)
        }
        var mode = AccessForm.APPROVAL
        var token: EditText? = null
        fun code() = mode.code(token?.text?.toString().orEmpty())
        val prompt = AlertDialog.Builder(this).setTitle("Adicionar computador")
            .setView(ScrollView(this).apply { addView(fields) })
            .setPositiveButton("Conectar") { clicked,_ ->
                if (stopped || clicked !== accessPrompt || accessPrompt?.isShowing != true) return@setPositiveButton
                val address = ip.text.toString().trim()
                if (address.isNotEmpty()) code()?.let {
                    closeAccess()
                    connect(address, it)
                }
            }.setNegativeButton("Cancelar",null).create()
        fun validate() {
            val valid = code() != null
            prompt.getButton(AlertDialog.BUTTON_POSITIVE).isEnabled = ip.text.isNotBlank() && valid
            val hint = when (mode) {
                AccessForm.APPROVAL -> getString(R.string.approval_help)
                AccessForm.PASSWORD -> getString(R.string.password_help) +
                    if (valid) "" else " " + getString(R.string.password_rules)
                AccessForm.INVITATION -> getString(if (valid || token?.text.isNullOrBlank())
                    R.string.invitation_help else R.string.invitation_invalid)
            }
            if (help.text != hint) help.text = hint
        }
        fun changeMode(next: AccessForm) {
            // Replace the editor too, so undo cannot restore a previous credential.
            token?.text?.clear()
            secret.removeAllViews()
            mode = next
            token = if (next == AccessForm.APPROVAL) null else EditText(this).apply {
                setHint(if (next == AccessForm.PASSWORD) R.string.view_password else R.string.session_invitation)
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
                isSaveEnabled = false
                doAfterTextChanged { validate() }
                secret.addView(this)
            }
            validate()
        }
        accessPrompt = prompt
        clearAccess = {
            token?.text?.clear()
            token = null
            secret.removeAllViews()
            ip.text.clear()
        }
        prompt.setOnDismissListener { if (accessPrompt === prompt) closeAccess() }
        prompt.show()
        guest.setOnCheckedChangeListener { _, checked ->
            invite.visibility = if (checked) View.GONE else View.VISIBLE
            if (checked) invite.isChecked = false
            changeMode(if (checked) AccessForm.PASSWORD else AccessForm.APPROVAL)
        }
        invite.setOnCheckedChangeListener { _, checked ->
            if (!guest.isChecked) changeMode(if (checked) AccessForm.INVITATION else AccessForm.APPROVAL)
        }
        ip.doAfterTextChanged { validate() }
        validate()
    }
    private fun scan() {
        worker?.cancel()
        message = ""; found.clear(); refresh()
        status.setText(R.string.searching)
        worker = Worker(this,"",null).also { it.start("") }
    }
    private fun disconnect(background: Boolean = false) {
        if (surface != null) {
            if (background) resume.interrupted(vault.hosts) else resume.clear()
        }
        resetInput()
        // Unplug while the worker still accepts input.
        releasePads()
        worker?.let { it.cancel(); finishReport(it) }
        worker = null
        home()
    }
    private fun pauseSession() {
        val active = worker ?: return
        if (paused || surface == null) return
        resetInput()
        active.send(x,y,0,0,absolute)
        paused = true
        surface?.keepScreenOn = false
        active.pause(true)
        refreshText()
        sound?.pause(true)
        if (LOCAL_FIXTURES && fixtureUnplug) {
            fixtureUnplug = false
            sound?.unplug()
        }
        micButton?.visibility = View.GONE
        val sheet = Dialog(this,android.R.style.Theme_Material_NoActionBar_Fullscreen)
        sheet.setCancelable(false)
        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(24),dp(16),dp(24),dp(16))
        }
        fun notice(text: String, size: Float, color: Int) {
            content.addView(label(text,size).apply { gravity = Gravity.CENTER; setTextColor(color) })
        }
        content.addView(label("Ⅱ",26f).apply {
            gravity = Gravity.CENTER
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            setTextColor(Color.rgb(17,19,33))
            background = android.graphics.drawable.GradientDrawable().apply {
                shape = android.graphics.drawable.GradientDrawable.OVAL
                setColor(Color.rgb(255,186,156))
            }
        },LinearLayout.LayoutParams(dp(56),dp(56)))
        notice("Pausa neste aparelho",23f,Color.WHITE)
        notice("O computador continua transmitindo. A imagem, o som e os controles estão suspensos aqui.",16f,Color.WHITE)
        notice("A câmera e o microfone ficam desligados até uma nova sessão.",14f,Color.LTGRAY)
        content.addView(LinearLayout(this).apply {
            gravity = Gravity.CENTER
            addView(action("Retomar sessão") {
                if (worker === active && paused && activityForeground) {
                    active.pause(false)
                    paused = false
                    surface?.keepScreenOn = true
                    refreshText()
                    sound?.pause(false)
                    sheet.dismiss()
                    dialog = null
                }
            }.apply {
                setTextColor(Color.BLACK)
                backgroundTintList = android.content.res.ColorStateList.valueOf(Color.rgb(255,186,156))
                minHeight = dp(52)
            })
            addView(action("Sair") { disconnect() }.apply {
                setTextColor(Color.rgb(255,143,138))
                backgroundTintList = android.content.res.ColorStateList.valueOf(Color.TRANSPARENT)
                minHeight = dp(52)
            })
        })
        sheet.setContentView(ScrollView(this).apply {
            isFillViewport = true
            setBackgroundColor(Color.rgb(17,19,33))
            addView(content)
        })
        dialog = sheet
        sheet.show()
    }
    private fun connect(ip: String, token: String, requireSaved: Boolean = false, resuming: Boolean = false) {
        if (stopped || !activityForeground || surface != null || accessPrompt != null || ip.isBlank()) return
        val review = nextAccess.prepare(ip,token,resuming)
        if (review == null) {
            startConnection(ip,token,requireSaved = requireSaved)
            return
        }
        val prompt = AlertDialog.Builder(this)
            .setTitle("Usar estes recursos nesta sessão?")
            .setMessage("${review.destination}\n\n${review.resources}")
            .setPositiveButton("Confirmar e conectar") { clicked,_ ->
                if (stopped || !activityForeground || surface != null || clicked !== accessPrompt ||
                    accessPrompt?.isShowing != true) return@setPositiveButton
                val credential = nextAccess.confirm(review) ?: return@setPositiveButton
                startConnection(review.destination,credential,requireSaved = requireSaved)
            }
            .setNegativeButton("Cancelar",null)
            .create()
        accessPrompt = prompt
        clearAccess = { nextAccess.dismiss(review) }
        prompt.setOnDismissListener { if (accessPrompt === prompt) closeAccess() }
        prompt.show()
    }

    @SuppressLint("ClickableViewAccessibility") // Touch listeners call performClick() on tap release.
    private fun startConnection(ip: String, token: String, fixtureAudio:Boolean=false, requireSaved: Boolean = false) {
        if (stopped) return
        closeAccess()
        closeText()
        permissionRequest.supersede()
        pendingCredential = token
        resume.begin(ip, explicitCredential = fixtureAudio || token.isNotEmpty())
        if (!fixtureAudio && token.isEmpty() && ip in vault.hosts) {
            val options = defaults().forComputer(profiles[ip])
            listen = options.first
            absolute = options.second
        }
        worker?.cancel(); worker = null; message = ""
        root.removeAllViews()
        bars(false)
        root.setBackgroundColor(Color.BLACK)
        status = label("Conectando a $ip…").apply { setTextColor(Color.WHITE) }
        root.addView(LinearLayout(this).apply {
            addView(status,LinearLayout.LayoutParams(0,-2,1f))
            micButton = action("Mic ativo · desligar") {
                worker?.mute()
                micButton?.visibility = View.GONE
            }.also { it.visibility = View.GONE; addView(it) }
            pauseButton = action("Pausar") { pauseSession() }.also { it.visibility=View.GONE; addView(it) }
            addView(action("Sair") { disconnect() })
        })
        root.addView(HorizontalScrollView(this).apply { addView(LinearLayout(this@MainActivity).apply {
            resumeAudio = action("Retomar áudio") { sound?.retry() }.also { it.visibility=View.GONE; addView(it) }
            gyro = action("Giroscópio") {
                if (aiming) stopMotion() else {
                    val device = sensors.getDefaultSensor(Sensor.TYPE_GYROSCOPE)
                    if (device != null && sensors.registerListener(this@MainActivity,device,25000)) {
                        aiming = true
                        gyro?.setText(R.string.gyro_stop)
                    }
                }
            }.also { it.visibility=View.GONE; addView(it) }
            cameraButton = action("Parar câmera") { worker?.hideCamera() }.also { it.visibility = View.GONE; addView(it) }
            appsButton = action("Aplicativos") {
                resetInput()
                worker?.send(this@MainActivity.x,this@MainActivity.y,0,0,absolute)
                catalog?.show()
            }.also { it.visibility = View.GONE; addView(it) }
            textButton = action("Texto") { review() }.also { it.visibility = View.GONE; addView(it) }
            gamepadToggle = action("Controle") {
                gamepadStrip?.let { strip -> showGamepadStrip(!strip.isVisible) }
            }.also { it.isVisible = false; addView(it) }
            overlayToggle = action("Overlay") { toggleOverlay() }.also { it.isVisible = false; addView(it) }
        }) })
        captureNotice = label(getString(R.string.capture_interrupted),14f).apply {
            setTextColor(Color.rgb(255,186,156))
            setPadding(dp(12),dp(4),dp(12),dp(4))
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            visibility = View.GONE
        }.also { root.addView(it) }
        val container = FrameLayout(this)
        root.addView(container, LinearLayout.LayoutParams(-1,0,1f))
        val view = SurfaceView(this)
        // Watching or playing with a controller does not touch the screen.
        view.keepScreenOn = true
        surface = view
        container.addView(view,FrameLayout.LayoutParams(-1,-1,Gravity.CENTER))
        diagnosticsPanel = label("", 11.5f).apply {
            visibility = View.GONE
            typeface = android.graphics.Typeface.MONOSPACE
            setTextColor(0xF5F1F5F9.toInt())
            setPadding(dp(10), dp(8), dp(12), dp(8))
            background = android.graphics.drawable.GradientDrawable().apply {
                setColor(0xCC0B0F17.toInt())
                cornerRadius = dp(10).toFloat()
                setStroke(1, 0x28FFFFFF)
            }
            isClickable = false
            isFocusable = false
            val params = FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.START).apply {
                setMargins(dp(10), dp(10), dp(10), dp(10))
            }
            container.addView(this, params)
        }
        container.addOnLayoutChangeListener { _,_,_,_,_,_,_,_,_ -> resize() }
        view.holder.addCallback(object: SurfaceHolder.Callback {
            override fun surfaceCreated(h: SurfaceHolder) {
                if (view !== surface) return
                if (worker != null) {
                    worker?.setSurface(h.surface)
                } else {
                    val credential = pendingCredential
                    pendingCredential = ""
                    worker = Worker(this@MainActivity,ip,h.surface,fixtureAudio).also {
                        it.textExchange.pause(!activityForeground || paused)
                        it.start(credential, requireSaved)
                    }
                    nextAccess.clear()
                    root.removeCallbacks(heartbeat)
                    root.post(heartbeat)
                }
            }
            override fun surfaceChanged(h: SurfaceHolder,format: Int,width: Int,height: Int) {}
            override fun surfaceDestroyed(h: SurfaceHolder) {
                if (view !== surface) return
                resetInput()
                worker?.send(x,y,0,0,absolute)
                worker?.suspendCapture()
                worker?.setSurface(null)
            }
        })
        fun canPoint() = view === surface && !paused && !observing && hasWindowFocus() && view.holder.surface.isValid
        view.contentDescription = getString(if (absolute) R.string.video_control else R.string.touchpad_control)
        view.setOnClickListener {
            if (canPoint() && buttons == 0) {
                worker?.send(x,y,1,keys,absolute)
                worker?.send(x,y,0,keys,absolute)
            }
        }
        if (!absolute) {
            touchpad = RemoteTouchpad(view, ::canPoint) { pressed, dx, dy ->
                buttons = pressed
                x += dx
                y += dy
                worker?.send(x,y,buttons,keys,false)
            }.also { view.setOnTouchListener(it) }
        } else view.setOnTouchListener { v, e ->
            if (!canPoint()) return@setOnTouchListener true
            if (e.actionMasked == MotionEvent.ACTION_DOWN) pointerActive = true
            if (!pointerActive) return@setOnTouchListener true
            if (e.actionMasked == MotionEvent.ACTION_CANCEL || e.pointerCount != 1) {
                pointerActive = false
                buttons = 0
                worker?.send(x,y,0,keys,true)
                return@setOnTouchListener true
            }
            if (e.actionMasked == MotionEvent.ACTION_UP) pointerActive = false
            if (v.width > 0 && v.height > 0) {
                x = (65535*e.x/v.width).toInt().coerceIn(0,65535)
                y = (65535*e.y/v.height).toInt().coerceIn(0,65535)
            }
            // Direct mode already pressed on DOWN. Announce the click before releasing.
            if (e.actionMasked == MotionEvent.ACTION_UP && buttons == 1) v.performClick()
            buttons = if (pointerActive) 1 else 0
            worker?.send(x,y,buttons,keys,true)
            true
        }
        val bar = LinearLayout(this)
        for (i in order()) {
            val mask = 1 shl i
            val button = action(keyNames[i]) {
                if (view === surface && !paused && !observing && hasWindowFocus() && (keys and mask)==0) {
                    worker?.send(x,y,buttons,keys or mask,absolute)
                    worker?.send(x,y,buttons,keys,absolute)
                }
            }
            button.setOnTouchListener { v, e ->
                if (view !== surface || paused || observing || !hasWindowFocus()) return@setOnTouchListener false
                when (e.actionMasked) {
                    MotionEvent.ACTION_DOWN -> { v.isPressed = true; held.finger(mask,true) }
                    MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                        // A physical press is already active, so the click only announces it.
                        if (e.actionMasked == MotionEvent.ACTION_UP && v.isPressed) v.performClick()
                        v.isPressed = false
                        held.finger(mask,false)
                    }
                }
                worker?.send(x,y,buttons,keys,absolute)
                true
            }
            bar.addView(button,LinearLayout.LayoutParams(0,-2,1f))
        }
        val padStrip = LinearLayout(this).apply { isVisible = false }
        val padButtons = listOf(
            "A" to { down: Boolean -> gamepadSlots.virtualButton(GamepadBridge.A, down) },
            "B" to { down: Boolean -> gamepadSlots.virtualButton(GamepadBridge.B, down) },
            "X" to { down: Boolean -> gamepadSlots.virtualButton(GamepadBridge.X, down) },
            "Y" to { down: Boolean -> gamepadSlots.virtualButton(GamepadBridge.Y, down) },
            "LB" to { down: Boolean -> gamepadSlots.virtualButton(GamepadBridge.LB, down) },
            "RB" to { down: Boolean -> gamepadSlots.virtualButton(GamepadBridge.RB, down) },
            "LT" to { down: Boolean -> gamepadSlots.virtualTrigger(left = true, down = down) },
            "RT" to { down: Boolean -> gamepadSlots.virtualTrigger(left = false, down = down) },
        )
        for ((name, update) in padButtons) {
            lateinit var button: Button
            button = action(name) {
                if (view === surface && !paused && !observing && hasWindowFocus() && !button.isPressed) {
                    update(true)?.let { worker?.sendGamepad(it) }
                    update(false)?.let { worker?.sendGamepad(it) }
                }
            }.apply {
                minWidth = 0
                minimumWidth = 0
                setPadding(dp(2), dp(6), dp(2), dp(6))
            }
            button.setOnTouchListener { v, e ->
                if (view !== surface || paused || observing || !hasWindowFocus()) return@setOnTouchListener false
                when (e.actionMasked) {
                    MotionEvent.ACTION_DOWN -> {
                        v.isPressed = true
                        update(true)?.let { worker?.sendGamepad(it) }
                    }
                    MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                        if (e.actionMasked == MotionEvent.ACTION_UP && v.isPressed) v.performClick()
                        v.isPressed = false
                        update(false)?.let { worker?.sendGamepad(it) }
                    }
                }
                true
            }
            padStrip.addView(button, LinearLayout.LayoutParams(0, -2, 1f))
        }
        gamepadStrip = padStrip
        root.addView(padStrip)
        keyBar = bar
        root.addView(bar)
        view.post(object: Runnable {
            override fun run() {
                if (surface !== view) return
                if (!paused && !observing && hasWindowFocus() && (buttons != 0 || keys != 0 || held.rightX != 0 || held.rightY != 0)) {
                    x += held.rightX; y += held.rightY
                    worker?.send(x,y,buttons,keys,absolute)
                }
                view.postDelayed(this,40)
            }
        })
    }
    override fun testSurface(source: Worker) {
        if (!LOCAL_FIXTURES || source !== worker || !fixtureReplaceSurface) return
        val view = surface ?: return
        view.visibility = View.INVISIBLE
        root.postDelayed({
            if (source === worker && surface === view) view.visibility = View.VISIBLE
        },120)
    }
    private fun resize() {
        val view = surface ?: return
        val container = view.parent as? FrameLayout ?: return
        val w = minOf(container.width,(container.height*ratio).toInt())
        if (w > 0 && (view.width != w || view.height != (w/ratio).toInt()))
            view.layoutParams = FrameLayout.LayoutParams(w,(w/ratio).toInt(),Gravity.CENTER)
    }
    private fun unavailableCatalog() {
        catalog?.dispose()
        catalog = null
        appsButton?.apply {
            setText(R.string.catalog_unavailable)
            isEnabled = false
            visibility = View.VISIBLE
        }
    }

    private fun renderOverlay(source: Worker) {
        val panel = diagnosticsPanel ?: return
        val (health, text) = source.overlayMetrics()
        val span = android.text.SpannableString(text)
        if (text.isNotEmpty()) {
            val dotColor = when (health) {
                SessionDiagnostics.Health.BAD -> 0xFFFF6B6B.toInt()
                SessionDiagnostics.Health.WARN -> 0xFFFFD166.toInt()
                SessionDiagnostics.Health.GOOD -> 0xFF6EE6AC.toInt()
            }
            span.setSpan(android.text.style.ForegroundColorSpan(dotColor), 0, 1, android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        panel.text = span
    }

    private fun toggleOverlay(explicit: Boolean? = null) {
        val panel = diagnosticsPanel ?: return
        val show = explicit ?: !panel.isVisible
        if (show) worker?.let { renderOverlay(it) }
        panel.isVisible = show
        prefs.edit { putBoolean("stream_overlay", show) }
    }

    private fun refreshMetrics(source: Worker) {
        val session = source.diagnostics
        if (diagnosticsPanel?.isVisible == true) renderOverlay(source)
        val rtt = session.rtt ?: return
        val line = getString(R.string.metrics,
            if (observing) getString(R.string.observer) else source.ip, rtt, session.bitrate.summary(),
            source.videoCodec.let { if (it.isEmpty()) "" else " · $it" })
        if (status.text != line) status.text = line
    }

    override fun event(source: Worker, kind: Int, text: String) {
        if (worker !== source) return
        when (kind) {
            0 -> {
                finishReport(source)
                worker = null
                if (source.ip.isEmpty()) {
                    status.text = if (message.isNotEmpty()) message else if (found.isEmpty()) "Nenhum computador encontrado. Ative o compartilhamento ou use o IP." else "Rede local"
                    refresh()
                } else {
                    resume.ended()
                    home()
                }
            }
            1 -> { found.add(text); refresh() }
            2 -> status.text = getString(R.string.compare,text)
            4,22 -> {
                if (kind == 4) {
                    if (measureNext && lastReport == null) {
                        source.diagnostics.beginRecording()
                        measureNext = false
                    }
                    source.frameLimit = frameLimit(source)
                    resume.connected(source.ip, vault.hosts)
                    if (source.catalogAccess.requested && !source.catalogAccess.allowed) unavailableCatalog()
                }
                pauseButton?.visibility = View.VISIBLE
                if (kind == 4 && source.hasSound) {
                    sound = SessionSound(this) { allowed, manual ->
                        if (source === worker) {
                            source.sound(allowed)
                            if (!allowed) {
                                source.suspendCapture()
                                micButton?.visibility = View.GONE
                            }
                            resumeAudio?.visibility = if (manual) View.VISIBLE else View.GONE
                        }
                    }.also { it.start() }
                }
                resetInput()
                observing = text == "Observador"
                desktopSession = text == "Desktop"
                if (observing) source.textExchange.revoke()
                refreshText()
                keyBar?.isVisible = !observing
                gamepadToggle?.isVisible = !observing
                overlayToggle?.isVisible = true
                if (kind == 4 && prefs.getBoolean("stream_overlay", false)) {
                    renderOverlay(source)
                    diagnosticsPanel?.isVisible = true
                }
                if (observing) showGamepadStrip(false)
                else connectPads()
                status.text = text
                if (!absolute && desktopSession && sensors.getDefaultSensor(Sensor.TYPE_GYROSCOPE)!=null) gyro?.visibility=View.VISIBLE
                status.setOnClickListener { toggleOverlay() }
            }
            7 -> {
                source.frameLimit = frameLimit(source)
                source.diagnostics.rtt = text
                refreshMetrics(source)
            }
            20 -> {
                source.diagnostics.bitrate.receive(text)
                refreshMetrics(source)
            }
            26 -> source.diagnostics.sound = text
            27 -> captureNotice?.isVisible = text == "on"
            24 -> {
                source.announceRate(text)
                refreshMetrics(source)
            }
            23 -> {
                refreshText()
                if (text == "retry") resume.interrupted(vault.hosts)
            }
            8 -> {
                source.textExchange.revoke()
                refreshText()
                if (source.ip.isNotEmpty()) resume.ended()
                message = if (source.ip.isNotEmpty() && resume.offered(vault.hosts) == source.ip)
                    "A conexão caiu. Confira a rede e tente novamente."
                else text
                status.text = message
            }
            13,14 -> refreshText()
            17 -> {
                cameraButton?.visibility = if (text=="on" && source.cameraAllowed) View.VISIBLE else View.GONE
                if (text=="on") source.showCamera()
            }
            19 -> {
                catalog?.dispose()
                catalog = null
                if (!source.catalogAccess.requested) return
                if (text != "on" || !source.catalogAccess.allowed) {
                    unavailableCatalog()
                    return
                }
                appsButton?.let { button ->
                    catalog = CatalogDialog(this, button) { index, close ->
                        source === worker && !paused && !observing && source.requestApp(index, close)
                    }
                }
            }
            18 -> if (source.catalogAccess.allowed) catalog?.receive(text)
            11 -> {
                micButton?.visibility = if (text=="on" && source.voiceAllowed) View.VISIBLE else View.GONE
                if (text != "on") Toast.makeText(this,"Microfone indisponível ou recusado",Toast.LENGTH_LONG).show()
            }
            9 -> {
                source.diagnostics.resolution = text.replace("x", "×")
                val (w,h) = text.split("x"); ratio = w.toFloat()/h.toFloat(); resize()
                if (diagnosticsPanel?.isVisible == true) renderOverlay(source)
            }
        }
    }
    private fun sendKey(event: KeyEvent): Boolean {
        if (surface != null && !paused && !observing && hasWindowFocus()) {
            val fromGamepad = event.isFromSource(InputDevice.SOURCE_GAMEPAD) ||
                event.isFromSource(InputDevice.SOURCE_JOYSTICK)
            if (GamepadBridge.isGamepadButton(event.keyCode) || (fromGamepad && GamepadBridge.isDpadKey(event.keyCode))) {
                if (event.action != KeyEvent.ACTION_DOWN && event.action != KeyEvent.ACTION_UP) return false
                if (event.repeatCount > 0 && event.action == KeyEvent.ACTION_DOWN) return true
                gamepadSlots.onKey(event.deviceId, event.keyCode, event.action == KeyEvent.ACTION_DOWN)
                    ?.let { worker?.sendGamepad(it) }
                return true
            }
            if (desktopSession) {
                ScancodeMap.mapExtendedPhysicalKey(event.keyCode)?.let { sc ->
                    if (event.action != KeyEvent.ACTION_DOWN && event.action != KeyEvent.ACTION_UP) return false
                    if (event.repeatCount > 0 && event.action == KeyEvent.ACTION_DOWN) return true
                    heldScancodes.onKey(event.deviceId, event.keyCode, sc, event.action == KeyEvent.ACTION_DOWN)
                        ?.let { (emit, down) -> worker?.sendKeyScancode(emit, down) }
                    return true
                }
            }
            val mask = when (event.keyCode) {
                KeyEvent.KEYCODE_W, KeyEvent.KEYCODE_DPAD_UP -> 1
                KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_DPAD_LEFT -> 2
                KeyEvent.KEYCODE_S, KeyEvent.KEYCODE_DPAD_DOWN -> 4
                KeyEvent.KEYCODE_D, KeyEvent.KEYCODE_DPAD_RIGHT -> 8
                KeyEvent.KEYCODE_SPACE -> 16
                KeyEvent.KEYCODE_E -> 32
                KeyEvent.KEYCODE_F -> 64
                else -> 0
            }
            if (mask != 0) {
                if (event.action != KeyEvent.ACTION_DOWN && event.action != KeyEvent.ACTION_UP) return false
                if (event.repeatCount > 0 && event.action == KeyEvent.ACTION_DOWN) return true
                held.key(event.deviceId,event.keyCode,mask,event.action == KeyEvent.ACTION_DOWN)
                worker?.send(x,y,buttons,keys,absolute)
                return true
            }
        }
        return false
    }
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus && surface != null) {
            resetInput(); worker?.send(x,y,0,0,absolute)
            worker?.suspendCapture(); micButton?.visibility = View.GONE
        }
        if (hasFocus) connectPads()
    }
    override fun onPause() {
        activityForeground = false
        worker?.textExchange?.pause(true)
        refreshText()
        super.onPause()
    }

    override fun onResume() {
        super.onResume()
        activityForeground = true
        worker?.textExchange?.pause(paused)
        refreshText()
    }

    override fun onStop() {
        stopped = true
        closeAccess()
        pendingCredential = ""
        // Keep an outstanding platform permission request. Its matching callback
        // may enable only that sensor when the activity is started again.
        val resetHome = nextAccess.summary().isNotEmpty() || measureNext
        nextAccess.clear(keepSystemRequest = true)
        measureNext = false
        getSystemService(InputManager::class.java).unregisterInputDeviceListener(this)
        if (worker != null || surface != null) disconnect(background = true)
        else if (resetHome) home()
        super.onStop()
    }
}
