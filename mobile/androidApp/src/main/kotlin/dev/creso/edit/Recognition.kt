package dev.creso.edit

import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import dev.creso.edit.platform.Heard
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

/** How long the user may pause within a sentence. Not every recognition service honors it. */
private const val PAUSE_MS = 1_200

/** Recognizes one utterance with the speech recognition of the phone. Must run on the main thread. */
internal suspend fun recognizeSpeech(context: Context, language: String, onText: (String) -> Unit): Heard {
    // A used one often refuses to start again right away.
    val recognizer = SpeechRecognizer.createSpeechRecognizer(context)
    try {
        return suspendCancellableCoroutine { waiting ->
            recognizer.setRecognitionListener(Listener(onText) { if (waiting.isActive) waiting.resume(it) })
            recognizer.startListening(
                Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                    .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                    .putExtra(RecognizerIntent.EXTRA_LANGUAGE, language)
                    .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
                    .putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, PAUSE_MS),
            )
        }
    } finally {
        recognizer.destroy()
    }
}

private class Listener(private val onText: (String) -> Unit, private val onEnd: (Heard) -> Unit) : RecognitionListener {
    /** Some services end with nothing after they understood a part. */
    private var soFar = ""

    override fun onPartialResults(partialResults: Bundle?) {
        soFar = best(partialResults) ?: return
        onText(soFar)
    }

    override fun onResults(results: Bundle?) = end(best(results) ?: soFar)

    override fun onError(error: Int) = when (error) {
        SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> end(soFar)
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

    override fun onReadyForSpeech(params: Bundle?) = Unit
    override fun onBeginningOfSpeech() = Unit
    override fun onRmsChanged(rmsdB: Float) = Unit
    override fun onBufferReceived(buffer: ByteArray?) = Unit
    override fun onEndOfSpeech() = Unit
    override fun onEvent(eventType: Int, params: Bundle?) = Unit
}
