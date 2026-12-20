package local.stream

import android.hardware.camera2.*
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.graphics.ImageFormat
import android.media.Image
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock

/** A short-lived camera session. Only the UI thread calls the native worker. */
class Preview(private val ui: MainActivity, private val owner: Worker) {
    private val thread = HandlerThread("stream-preview").apply { start() }
    private val handler = Handler(thread.looper)
    private var camera: CameraDevice? = null
    private var reader: ImageReader? = null
    private var last = 0L
    @Volatile private var closed = false
    private fun failed() {
        ui.runOnUiThread { if (!closed) owner.hideCamera() }
    }
    fun close() {
        if (closed) return
        closed = true
        handler.post {
            camera?.close()
            reader?.close()
            thread.quitSafely()
        }
    }
    fun start() {
        handler.post {
            if (closed) return@post
            try {
                if (ui.checkSelfPermission(android.Manifest.permission.CAMERA) != android.content.pm.PackageManager.PERMISSION_GRANTED) {
                    failed()
                    return@post
                }
                val service = ui.getSystemService(CameraManager::class.java)
                val id = service.cameraIdList.first {
                    service.getCameraCharacteristics(it)[CameraCharacteristics.LENS_FACING] == CameraCharacteristics.LENS_FACING_FRONT
                }
                val sizes = service.getCameraCharacteristics(id)[CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP]!!
                    .getOutputSizes(ImageFormat.YUV_420_888)
                val size = sizes.filter { it.width >= 160 && it.height >= 90 }.minBy { it.width * it.height }
                val source = ImageReader.newInstance(size.width,size.height,ImageFormat.YUV_420_888,3)
                reader = source
                source.setOnImageAvailableListener({ stream ->
                    if (!closed) runCatching {
                        stream.acquireLatestImage()?.use { image ->
                            val now = SystemClock.elapsedRealtime()
                            if (now-last >= 330) {
                                last = now
                                val bytes = convert(image)
                                ui.runOnUiThread { if (!closed) owner.frame(bytes) }
                            }
                        }
                    }.onFailure { failed() }
                },handler)
                service.openCamera(id,object: CameraDevice.StateCallback() {
                    override fun onDisconnected(device: CameraDevice) { device.close(); failed() }
                    override fun onError(device: CameraDevice,error: Int) { device.close(); failed() }
                    override fun onOpened(device: CameraDevice) {
                        if (closed) { device.close(); return }
                        camera = device
                        runCatching {
                            val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply { addTarget(source.surface) }.build()
                            val callback = object: CameraCaptureSession.StateCallback() {
                                override fun onConfigured(session: CameraCaptureSession) {
                                    if (closed) { session.close(); return }
                                    runCatching { session.setRepeatingRequest(request,null,handler) }.onFailure { failed() }
                                }
                                override fun onConfigureFailed(session: CameraCaptureSession) { failed() }
                            }
                            if (android.os.Build.VERSION.SDK_INT>=28) {
                                val config = SessionConfiguration(SessionConfiguration.SESSION_REGULAR,
                                    listOf(OutputConfiguration(source.surface)),{ job -> handler.post(job) },callback)
                                device.createCaptureSession(config)
                            } else {
                                @Suppress("DEPRECATION")
                                device.createCaptureSession(listOf(source.surface),callback,handler)
                            }
                        }.onFailure { failed() }
                    }
                },handler)
            } catch (_: Exception) { failed() }
        }
    }
    private fun convert(image: Image): ByteArray {
        val planes = image.planes
        fun read(i: Int,x: Int,y: Int):Int {
            val p = planes[i]
            return p.buffer.get(p.buffer.position()+y*p.rowStride+x*p.pixelStride).toInt() and 255
        }
        val bytes = ByteArray(160*90*4)
        val scale = minOf(image.width/160f,image.height/90f)
        for (row in 0 until 90) for (column in 0 until 160) {
            val x = (image.width/2+(column-80)*scale).toInt()
            val y = (image.height/2+(row-45)*scale).toInt()
            val l = 298*(read(0,x,y)-16)+128
            val u = read(1,x/2,y/2)-128
            val v = read(2,x/2,y/2)-128
            val i = (row*160+column)*4
            bytes[i] = ((l+516*u) shr 8).coerceIn(0,255).toByte()
            bytes[i+1] = ((l-100*u-208*v) shr 8).coerceIn(0,255).toByte()
            bytes[i+2] = ((l+409*v) shr 8).coerceIn(0,255).toByte()
            bytes[i+3] = -1
        }
        return bytes
    }
}
