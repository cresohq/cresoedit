package dev.creso.edit

import android.Manifest
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import dev.creso.edit.platform.DictationAudio
import dev.creso.edit.platform.DictationSound
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/** Records dictated messages. The app is on screen meanwhile, so it needs no service. */
class AndroidDictationAudio(private val context: Context, private val requests: ActivityRequests) : DictationAudio {
    override suspend fun prepare(): String? =
        if (requests.permission(Manifest.permission.RECORD_AUDIO)) null else "Allow the microphone for CresoEdit in the system settings."

    override fun start(onSound: (ByteArray) -> Unit, onInterrupted: () -> Unit): DictationSound? {
        val manager = context.getSystemService(AudioManager::class.java)
        // Music pauses meanwhile. Whoever takes the sound away, such as a phone call, ends the recording.
        val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_ASSISTANT).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build(),
            )
            .setOnAudioFocusChangeListener { change ->
                if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) onInterrupted()
            }.build()
        // During a phone call nobody else gets it.
        if (manager.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return null
        val microphone = Microphone.open()
        if (microphone == null) {
            manager.abandonAudioFocusRequest(focus)
            return null
        }
        return AndroidDictationSound(microphone, { manager.abandonAudioFocusRequest(focus) }, onSound, onInterrupted)
    }
}

private class AndroidDictationSound(
    private val microphone: Microphone,
    private val onClosed: () -> Unit,
    onSound: (ByteArray) -> Unit,
    onInterrupted: () -> Unit,
) : DictationSound {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    init {
        scope.launch {
            for (pcm in microphone.sound) onSound(pcm)
            // The system ended it.
            onInterrupted()
        }
    }

    override fun close() {
        scope.cancel()
        microphone.close()
        onClosed()
    }
}
