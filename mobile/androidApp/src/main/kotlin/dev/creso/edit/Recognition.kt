package dev.creso.edit

import android.content.Context
import android.content.Intent
import android.media.AudioFormat
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.annotation.RequiresApi
import dev.creso.edit.call.CallInput
import dev.creso.edit.call.EarlySound
import dev.creso.edit.call.HeadsetRoute
import dev.creso.edit.call.SoundDevice
import dev.creso.edit.call.SpokenParts
import dev.creso.edit.platform.Heard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelChildren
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
internal class Recognition(private val context: Context, private val headset: HeadsetRoute?) {
    private val early = EarlySound()

    /** See [dev.creso.edit.platform.CallSound.listen]. */
    suspend fun listen(language: String, onReady: (Boolean) -> Unit, onText: (String) -> Unit, onSound: (ByteArray) -> Unit): Heard {
        val parts = SpokenParts(onText)
        while (true) {
            headset?.want(early.isWorthTrying || mayStayOn())
            val input = headset?.input() ?: CallInput.Phone
            val heard = untilChanged(input, parts) { hear(input, language, onReady, parts, onSound) }
            if (heard != null) return parts.end(heard)
            parts.cut()
            onReady(false)
        }
    }

    /**
     * Without words, the recognition gets one try of its own. It can use a classic headset that is on, and
     * the user may start to speak while it would be turned off and on again.
     */
    private fun mayStayOn(): Boolean {
        val input = headset?.route?.value?.input as? CallInput.Headset ?: return false
        return !early.isDeaf && input.device.kind == SoundDevice.Kind.BluetoothClassic
    }

    /** Returns `null` when [input] is not the right one any more. */
    private suspend fun untilChanged(input: CallInput, parts: SpokenParts, hear: suspend () -> Heard?): Heard? {
        if (headset == null) return hear()
        return coroutineScope {
            val heard = CompletableDeferred<Heard?>()
            launch { heard.complete(hear()) }
            launch {
                headset.route.first { it.input != input }
                heard.complete(null)
            }
            if (parts.hasEarlierPart) {
                // The user may have ended the sentence just when the headset came or went.
                launch {
                    delay(REST_WAIT_MS)
                    if (!parts.isGoingOn) heard.complete(Heard.Nothing)
                }
            }
            heard.await().also { coroutineContext.cancelChildren() }
        }
    }

    /** Listens with [input], or returns `null` when another one has to be chosen. */
    private suspend fun hear(
        input: CallInput,
        language: String,
        onReady: (Boolean) -> Unit,
        parts: SpokenParts,
        onSound: (ByteArray) -> Unit,
    ): Heard? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && early.isWorthTrying && input != CallInput.Recognition) {
            parts.isRecorded = true
            record(input, language, onReady, parts, onSound)?.let { return it }
            // The recognition gets the headset the way it is used to.
            if (input is CallInput.Headset && ((!early.isWorthTrying && !mayStayOn()) || headset?.route?.value?.input != input)) return null
        }
        parts.isRecorded = false
        if (parts.isContinued) delay(RESTART_MS)
        return recognize(context, language, null, { onReady(true) }, parts::heard).also { early.endedWithout(it is Heard.Words) }
    }

    /** Returns `null` when the microphone is not available, or the recognition cannot use the sound of the app. */
    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private suspend fun record(
        input: CallInput,
        language: String,
        onReady: (Boolean) -> Unit,
        parts: SpokenParts,
        onSound: (ByteArray) -> Unit,
    ): Heard? {
        val device = (input as? CallInput.Headset)?.let {
            BluetoothHeadset.microphone(context.getSystemService(AudioManager::class.java), it.device)
        }
        val microphone = if (input is CallInput.Headset && device == null) null else Microphone.open(device)
        microphone?.use {
            if (device == null || microphone.awaitSoundOf(device)) {
                onReady(true)
                if (parts.isContinued) delay(RESTART_MS)
                val heard = coroutineScope {
                    val recording = launch { for (pcm in microphone.sound) onSound(pcm) }
                    listenTo(microphone, language, parts::heard).also { recording.cancel() }
                }
                return if (heard is Heard.Words) heard.copy(isRecorded = true) else heard
            }
        }
        if (input is CallInput.Headset) headset?.failed()
        return null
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

    private companion object {
        /** Some services refuse to start again right away. */
        const val RESTART_MS = 300L
        const val LAST_WORDS_MS = 2_000L

        /** How long the user may take to go on with a sentence after the microphone changed. */
        const val REST_WAIT_MS = 5_000L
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
