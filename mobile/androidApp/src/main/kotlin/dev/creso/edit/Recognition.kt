package dev.creso.edit

import android.content.Context
import android.content.Intent
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.annotation.RequiresApi
import dev.creso.edit.call.EarlySound
import dev.creso.edit.platform.Heard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** How long the user may pause within a sentence. */
private const val PAUSE_MS = 1_500L

/**
 * How long the user may take to begin. Google's recognition gives up after its limit for a pause, also
 * before the first word, so it gets this one, and the app ends the sentence itself.
 */
private const val LONGEST_SILENCE_MS = 15_000

/** How long the last, better version of the text may take. */
private const val FINAL_WAIT_MS = 2_000L

/**
 * Speech recognition of the phone that loses no words: the app records from the first moment on, also
 * while the recognition starts or starts again, and hands it the sound. Used from the main thread.
 */
internal class Recognition(private val context: Context) {
    private val early = EarlySound()

    /** See [dev.creso.edit.platform.CallSound.listen]. */
    suspend fun listen(language: String, onReady: () -> Unit, onText: (String) -> Unit, onSound: (ByteArray) -> Unit): Heard {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && early.isWorthTrying && !hasBluetoothMicrophone()) {
            Microphone.open()?.use { microphone ->
                onReady()
                val heard = coroutineScope {
                    val recording = launch { for (pcm in microphone.sound) onSound(pcm) }
                    listenTo(microphone, language, onText).also { recording.cancel() }
                }
                if (heard != null) return if (heard is Heard.Words) heard.copy(isRecorded = true) else heard
            }
        }
        return recognize(context, language, null, onReady, onText).also { early.endedWithout(it is Heard.Words) }
    }

    /** Returns `null` when the recognition cannot use the sound of the app. */
    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private suspend fun listenTo(microphone: Microphone, language: String, onText: (String) -> Unit): Heard? {
        while (true) {
            val heard = recognize(microphone, language, onText)
            if (heard == null || heard is Heard.Failed) {
                early.failed()
                return heard.takeIf { early.isWorthTrying }
            }
            early.ended(heard is Heard.Words)
            if (heard is Heard.Words || !early.isWorthTrying) return heard
            // Silence. The microphone stays on, so the next words are not lost either.
            delay(RESTART_MS)
            microphone.rewind()
        }
    }

    /** Returns `null` when nobody reads the sound. */
    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private suspend fun recognize(microphone: Microphone, language: String, onText: (String) -> Unit): Heard? {
        val (output, input) = ParcelFileDescriptor.createPipe()
        var hasText = false
        try {
            return coroutineScope {
                val heard = async {
                    recognize(context, language, output, {}) {
                        hasText = true
                        onText(it)
                    }
                }
                val feeding = launch {
                    microphone.feed(input)
                    // A recognition that is about to end does not read any more either.
                    delay(LAST_WORDS_MS)
                    if (!hasText) heard.cancel()
                }
                try {
                    heard.await()
                } catch (stopped: CancellationException) {
                    // Only the recognition was stopped, not the whole call.
                    ensureActive()
                    null
                } finally {
                    feeding.cancel()
                }
            }
        } finally {
            output.close()
            input.close()
        }
    }

    /** The app would record with the phone, which may be in a pocket. The recognition can use the headset. */
    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private fun hasBluetoothMicrophone(): Boolean =
        context.getSystemService(AudioManager::class.java).getDevices(AudioManager.GET_DEVICES_INPUTS).any {
            it.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO || it.type == AudioDeviceInfo.TYPE_BLE_HEADSET
        }

    private companion object {
        /** Some services refuse to start again right away. */
        const val RESTART_MS = 300L
        const val LAST_WORDS_MS = 2_000L
    }
}

/**
 * Recognizes one utterance in [sound], or with the microphone. [onReady] is called when the recognition
 * listens; what is said before that is lost to it.
 */
@OptIn(FlowPreview::class)
private suspend fun recognize(
    context: Context,
    language: String,
    sound: ParcelFileDescriptor?,
    onReady: () -> Unit,
    onText: (String) -> Unit,
): Heard {
    val ended = CompletableDeferred<Heard>()
    val text = MutableStateFlow("")
    // A used one often refuses to start again right away.
    val recognizer = SpeechRecognizer.createSpeechRecognizer(context)
    recognizer.setRecognitionListener(
        Listener(onReady, ended::complete) {
            text.value = it
            onText(it)
        },
    )
    val request = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        .putExtra(RecognizerIntent.EXTRA_LANGUAGE, language)
        .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        .putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, LONGEST_SILENCE_MS)
    if (sound != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        request.putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE, sound)
            .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_CHANNEL_COUNT, 1)
            .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_ENCODING, AudioFormat.ENCODING_PCM_16BIT)
            .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_SAMPLING_RATE, Microphone.SAMPLE_RATE)
    }
    try {
        recognizer.startListening(request)
        return coroutineScope {
            val pauses = launch {
                text.first { it.isNotEmpty() }
                text.debounce(PAUSE_MS).first()
                recognizer.stopListening()
                delay(FINAL_WAIT_MS)
                ended.complete(Heard.Words(text.value))
            }
            ended.await().also { pauses.cancel() }
        }
    } finally {
        recognizer.destroy()
    }
}

private class Listener(
    private val onReady: () -> Unit,
    private val onEnd: (Heard) -> Unit,
    private val onText: (String) -> Unit,
) : RecognitionListener {
    /** Some services end with nothing after they understood a part. */
    private var soFar = ""

    override fun onPartialResults(partialResults: Bundle?) {
        soFar = best(partialResults) ?: return
        onText(soFar)
    }

    override fun onResults(results: Bundle?) = end(best(results) ?: soFar)

    override fun onError(error: Int) = when {
        soFar.isNotEmpty() || error == SpeechRecognizer.ERROR_NO_MATCH || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT ->
            end(soFar)
        else -> onEnd(Heard.Failed(reason(error)))
    }

    private fun end(text: String) = onEnd(if (text.isBlank()) Heard.Nothing else Heard.Words(text))

    private fun best(results: Bundle?): String? =
        results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.takeIf { it.isNotBlank() }

    private fun reason(error: Int): String = when (error) {
        SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT ->
            "The phone's speech recognition needs the internet for this language."
        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS ->
            "The phone's speech recognition may not use the microphone. Check its permissions in the system settings."
        SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED, SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE ->
            "The phone's speech recognition does not have this language. Choose another one in the Live options."
        else -> "The phone's speech recognition does not work right now. Turn the microphone on to try again."
    }

    override fun onReadyForSpeech(params: Bundle?) = onReady()
    override fun onBeginningOfSpeech() = Unit
    override fun onRmsChanged(rmsdB: Float) = Unit
    override fun onBufferReceived(buffer: ByteArray?) = Unit
    override fun onEndOfSpeech() = Unit
    override fun onEvent(eventType: Int, params: Bundle?) = Unit
}
