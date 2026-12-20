package local.stream

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper

internal class SessionSound(private val context: Context, private val onChange: (Boolean, Boolean) -> Unit) {
    private val manager = context.getSystemService(AudioManager::class.java)
    private val policy = SoundPolicy()
    private var active = false
    private val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_GAME)
            .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build())
        .setWillPauseWhenDucked(true)
        .setOnAudioFocusChangeListener({ change ->
            if (active) {
                policy.focus(change == AudioManager.AUDIOFOCUS_GAIN,change == AudioManager.AUDIOFOCUS_LOSS)
                applyPolicy()
            }
        },Handler(Looper.getMainLooper())).build()
    private val receiver = object: BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) unplug()
        }
    }
    fun unplug() {
        if (!active) return
        policy.unplug()
        applyPolicy()
    }
    private fun applyPolicy() = onChange(policy.audible, policy.manual && !policy.paused)
    fun start() {
        if (active) return
        val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
        if (Build.VERSION.SDK_INT >= 33) context.registerReceiver(receiver,filter,Context.RECEIVER_NOT_EXPORTED)
        else context.registerReceiver(receiver,filter)
        active = true
        retry()
    }
    fun retry() {
        if (!active || policy.paused) return
        policy.retry(manager.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
        applyPolicy()
    }
    fun pause(value: Boolean) {
        if (!active || policy.paused == value) return
        policy.pause(value)
        if (value) {
            applyPolicy()
            manager.abandonAudioFocusRequest(request)
            policy.focus(false)
        } else if (!policy.manual) retry()
        else applyPolicy()
    }
    fun close() {
        if (!active) return
        active = false
        context.unregisterReceiver(receiver)
        manager.abandonAudioFocusRequest(request)
    }
}
