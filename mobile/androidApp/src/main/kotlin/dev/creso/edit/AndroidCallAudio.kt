package dev.creso.edit

import android.Manifest
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.speech.SpeechRecognizer
import dev.creso.edit.call.CallStatus
import dev.creso.edit.platform.CallAudio
import dev.creso.edit.platform.CallAudioEvent
import dev.creso.edit.platform.CallSound
import dev.creso.edit.platform.Heard
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.Locale
import kotlin.time.Instant

/** Live calls with the speech recognition of the phone and its media volume. */
class AndroidCallAudio(private val context: Context, private val requests: ActivityRequests) : CallAudio {
    override val language: String get() = Locale.getDefault().toLanguageTag()

    override suspend fun prepare(): String? {
        if (!SpeechRecognizer.isRecognitionAvailable(context)) {
            return "This phone has no speech recognition. Install one, for example the Google app."
        }
        if (!requests.permission(Manifest.permission.RECORD_AUDIO)) {
            return "Allow the microphone for CresoEdit in the system settings."
        }
        // Only for the notification with "Hang Up"; the call works without it.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) requests.permission(Manifest.permission.POST_NOTIFICATIONS)
        return null
    }

    override fun start(onEvent: (CallAudioEvent) -> Unit): CallSound = AndroidCallSound(context, onEvent)
}

private class AndroidCallSound(private val context: Context, private val onEvent: (CallAudioEvent) -> Unit) : CallSound {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val manager = context.getSystemService(AudioManager::class.java)
    private val attributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()

    /**
     * Music pauses during a call. The speech recognition takes the focus over and over again, so
     * losing it means nothing here.
     */
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        .setAudioAttributes(attributes).setOnAudioFocusChangeListener {}.build()
    private val voice = CallVoice(attributes, scope)

    /** Before Android 13, the speech recognition cannot use the sound of the app. */
    private val headset =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) BluetoothHeadset(manager, scope).route else null
    private val recognition = Recognition(context, headset)

    init {
        manager.requestAudioFocus(focus)
        CallService.start(context) { onEvent(CallAudioEvent.HangUp) }
        scope.launch { watchPhoneCalls() }
        headset?.let { scope.launch { it.route.collect(voice::follow) } }
    }

    /** Asking for the mode needs no permission, unlike listening to phone calls. */
    private suspend fun watchPhoneCalls() {
        var wasBusy = false
        while (true) {
            val isBusy = when (manager.mode) {
                AudioManager.MODE_NORMAL -> false
                // With a headset, the speech recognition may use this mode as well. Apps that call ring first.
                AudioManager.MODE_IN_COMMUNICATION -> wasBusy
                else -> true
            }
            if (isBusy != wasBusy) {
                wasBusy = isBusy
                if (isBusy) {
                    headset?.pause()
                } else {
                    manager.requestAudioFocus(focus)
                    headset?.resume()
                }
                onEvent(if (isBusy) CallAudioEvent.Paused else CallAudioEvent.Resumed)
            }
            delay(MODE_CHECK_MS)
        }
    }

    override suspend fun listen(language: String, onReady: (Boolean) -> Unit, onText: (String) -> Unit, onSound: (ByteArray) -> Unit): Heard =
        recognition.listen(language, onReady, onText, onSound)

    override fun play(pcm: ByteArray) = voice.play(pcm)

    override suspend fun awaitSilence() = voice.awaitSilence()

    /** The end of a phone call is always noticed. */
    override fun resume() = Unit

    override fun stopPlaying() = voice.stop()

    override fun show(status: CallStatus, since: Instant?) = CallService.show(context, status, since)

    override fun close() {
        headset?.close()
        scope.cancel()
        voice.close()
        manager.abandonAudioFocusRequest(focus)
        CallService.stop()
    }

    private companion object {
        const val MODE_CHECK_MS = 500L
    }
}
