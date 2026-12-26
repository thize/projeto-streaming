package local.stream.tv

import android.content.pm.PackageManager
import local.stream.Picture
import kotlin.math.abs
import kotlin.math.roundToInt

internal fun isTelevision(packages: PackageManager) =
    packages.hasSystemFeature(PackageManager.FEATURE_LEANBACK) ||
        packages.hasSystemFeature("amazon.hardware.fire_tv")

private const val SMALL_MEMORY = 2L * 1024 * 1024 * 1024
internal const val SMALL_MBPS = 10

internal fun smallDevice(lowRam: Boolean, totalBytes: Long) = lowRam || totalBytes < SMALL_MEMORY

/** Cheap TVs and sticks: Full HD at most, 60 fps at most and a modest rate unless one was chosen. */
internal fun tvPicture(chosen: Picture, small: Boolean): Picture {
    if (!small) return chosen
    return chosen.copy(
        resolution = if (chosen.resolution == Picture.COMPUTER) Picture.AUTOMATIC else chosen.resolution,
        fps = minOf(chosen.fps, 60),
        mbps = if (chosen.mbps == 0) SMALL_MBPS else chosen.mbps)
}

internal data class ScreenMode(val id: Int, val width: Int, val height: Int, val rate: Float)

/** The mode of the current size whose refresh rate shows every frame evenly, or 0 to leave it alone. */
internal fun preferredMode(modes: List<ScreenMode>, current: ScreenMode, fps: Int): Int {
    fun cadence(mode: ScreenMode): Int? {
        val times = (mode.rate / fps).roundToInt()
        return times.takeIf { it >= 1 && abs(mode.rate - it * fps) <= 0.15f * it }
    }
    return modes.filter { it.width == current.width && it.height == current.height && cadence(it) != null }
        .minWithOrNull(compareBy<ScreenMode> { cadence(it) }.thenBy { abs(it.rate / cadence(it)!! - fps) })
        ?.id ?: 0
}
