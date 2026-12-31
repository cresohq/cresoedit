package dev.creso.edit

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import androidx.core.content.ContextCompat
import dev.creso.edit.platform.ReplyAudio
import dev.creso.edit.platform.ReplySound
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel

/** Replies with the media volume of the phone. */
class AndroidReplyAudio(private val context: Context) : ReplyAudio {
    override fun start(onInterrupted: () -> Unit): ReplySound = AndroidReplySound(context, onInterrupted)
}

private class AndroidReplySound(private val context: Context, private val onInterrupted: () -> Unit) : ReplySound {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val manager = context.getSystemService(AudioManager::class.java)
    private val attributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()

    /** Music pauses meanwhile. A short sound of another app does not end the reading. */
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        .setAudioAttributes(attributes)
        .setOnAudioFocusChangeListener { change ->
            if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) onInterrupted()
        }.build()

    /** The headphones are gone, and the loudspeaker would go on. */
    private val unplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = onInterrupted()
    }
    private val player = PcmPlayer(attributes, scope)

    init {
        manager.requestAudioFocus(focus)
        val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
        ContextCompat.registerReceiver(context, unplugged, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    override val playedBytes: Long get() = player.playedBytes()

    override fun play(pcm: ByteArray) = player.play(pcm)

    override suspend fun awaitSilence() = player.awaitSilence()

    override fun close() {
        context.unregisterReceiver(unplugged)
        scope.cancel()
        player.close()
        manager.abandonAudioFocusRequest(focus)
    }
}
