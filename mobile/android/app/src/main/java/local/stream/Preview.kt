package local.stream

import android.hardware.camera2.*
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.graphics.Bitmap
import android.graphics.ImageFormat
import androidx.core.graphics.createBitmap
import android.media.Image
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import java.io.ByteArrayOutputStream

/** A short-lived camera session. Only the UI thread calls the native worker. */
class Preview(private val ui: android.app.Activity, private val owner: Worker) {
    private val thread = HandlerThread("stream-preview").apply { start() }
    private val handler = Handler(thread.looper)
    private var camera: CameraDevice? = null
    private var reader: ImageReader? = null
    private var last = 0L
    private val virtualGate = VirtualCameraGate(initialAllowed = owner.cameraAllowed)
    private var virtualBitmap: Bitmap? = null
    private var virtualPixels: IntArray? = null
    private val jpegOut = ByteArrayOutputStream(32768)
    @Volatile private var closed = false
    private fun failed() {
        ui.runOnUiThread { if (!closed) owner.hideCamera() }
    }
    fun close() {
        if (closed) return
        closed = true
        virtualGate.revoke()
        handler.post {
            camera?.close()
            reader?.close()
            virtualBitmap?.recycle()
            virtualBitmap = null
            virtualPixels = null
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
                val size = sizes.filter { it.width >= VirtualCameraFrame.WIDTH && it.height >= VirtualCameraFrame.HEIGHT }
                    .minByOrNull { it.width * it.height }
                    ?: sizes.filter { it.width >= 160 && it.height >= 90 }.minBy { it.width * it.height }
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
                            if (owner.cameraAllowed && virtualGate.shouldSend(now)) {
                                val jpeg = encodeVirtual(image)
                                if (jpeg != null) ui.runOnUiThread { if (!closed) owner.virtualFrame(jpeg) }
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
        val yPlane = planes[0]; val uPlane = planes[1]; val vPlane = planes[2]
        val yBuf = yPlane.buffer; val uBuf = uPlane.buffer; val vBuf = vPlane.buffer
        val yBase = yBuf.position(); val uBase = uBuf.position(); val vBase = vBuf.position()
        val yRow = yPlane.rowStride; val uRow = uPlane.rowStride; val vRow = vPlane.rowStride
        val yPix = yPlane.pixelStride; val uPix = uPlane.pixelStride; val vPix = vPlane.pixelStride
        val maxX = image.width - 1; val maxY = image.height - 1
        val maxCx = maxX / 2; val maxCy = maxY / 2
        val bytes = ByteArray(160*90*4)
        val scale = minOf(image.width/160f,image.height/90f)
        for (row in 0 until 90) {
            val y = (image.height/2+(row-45)*scale).toInt().coerceIn(0, maxY)
            val cy = (y / 2).coerceIn(0, maxCy)
            for (column in 0 until 160) {
                val x = (image.width/2+(column-80)*scale).toInt().coerceIn(0, maxX)
                val cx = (x / 2).coerceIn(0, maxCx)
                val l = 298*((yBuf.get(yBase+y*yRow+x*yPix).toInt() and 255)-16)+128
                val u = (uBuf.get(uBase+cy*uRow+cx*uPix).toInt() and 255)-128
                val v = (vBuf.get(vBase+cy*vRow+cx*vPix).toInt() and 255)-128
                val i = (row*160+column)*4
                bytes[i] = ((l+516*u) shr 8).coerceIn(0,255).toByte()
                bytes[i+1] = ((l-100*u-208*v) shr 8).coerceIn(0,255).toByte()
                bytes[i+2] = ((l+409*v) shr 8).coerceIn(0,255).toByte()
                bytes[i+3] = -1
            }
        }
        return bytes
    }
    private fun encodeVirtual(image: Image): ByteArray? {
        val w = VirtualCameraFrame.WIDTH
        val h = VirtualCameraFrame.HEIGHT
        val pixels = virtualPixels ?: IntArray(w * h).also { virtualPixels = it }
        val bitmap = virtualBitmap ?: createBitmap(w, h).also { virtualBitmap = it }
        val planes = image.planes
        val yPlane = planes[0]; val uPlane = planes[1]; val vPlane = planes[2]
        val yBuf = yPlane.buffer; val uBuf = uPlane.buffer; val vBuf = vPlane.buffer
        val yBase = yBuf.position(); val uBase = uBuf.position(); val vBase = vBuf.position()
        val yRow = yPlane.rowStride; val uRow = uPlane.rowStride; val vRow = vPlane.rowStride
        val yPix = yPlane.pixelStride; val uPix = uPlane.pixelStride; val vPix = vPlane.pixelStride
        val maxX = image.width - 1; val maxY = image.height - 1
        val maxCx = maxX / 2; val maxCy = maxY / 2
        val scale = minOf(image.width / w.toFloat(), image.height / h.toFloat())
        val halfW = w / 2
        val halfH = h / 2
        for (row in 0 until h) {
            val y = (image.height / 2 + (row - halfH) * scale).toInt().coerceIn(0, maxY)
            val cy = (y / 2).coerceIn(0, maxCy)
            val outRow = row * w
            val yOffset = yBase + y * yRow
            val uOffset = uBase + cy * uRow
            val vOffset = vBase + cy * vRow
            for (column in 0 until w) {
                val x = (image.width / 2 + (column - halfW) * scale).toInt().coerceIn(0, maxX)
                val cx = (x / 2).coerceIn(0, maxCx)
                val l = 298 * ((yBuf.get(yOffset + x * yPix).toInt() and 255) - 16) + 128
                val u = (uBuf.get(uOffset + cx * uPix).toInt() and 255) - 128
                val v = (vBuf.get(vOffset + cx * vPix).toInt() and 255) - 128
                val r = ((l + 409 * v) shr 8).coerceIn(0, 255)
                val g = ((l - 100 * u - 208 * v) shr 8).coerceIn(0, 255)
                val b = ((l + 516 * u) shr 8).coerceIn(0, 255)
                pixels[outRow + column] = (0xFF shl 24) or (r shl 16) or (g shl 8) or b
            }
        }
        bitmap.setPixels(pixels, 0, w, 0, 0, w, h)
        return VirtualCameraFrame.selectQuality { quality ->
            jpegOut.reset()
            if (bitmap.compress(Bitmap.CompressFormat.JPEG, quality, jpegOut)) jpegOut.toByteArray() else null
        }
    }
}
