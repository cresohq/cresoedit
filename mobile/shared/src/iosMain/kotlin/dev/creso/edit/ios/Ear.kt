package dev.creso.edit.ios

import dev.creso.edit.call.Downsampler
import dev.creso.edit.platform.Heard
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.get
import kotlinx.cinterop.set
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import platform.AVFAudio.AVAudioEngine
import platform.AVFAudio.AVAudioFormat
import platform.AVFAudio.AVAudioPCMBuffer
import platform.Foundation.NSError
import platform.Foundation.NSLocale
import platform.Foundation.localeIdentifier
import platform.Speech.SFSpeechAudioBufferRecognitionRequest
import platform.Speech.SFSpeechRecognizer
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeMark
import kotlin.time.TimeSource

/** What the speech recognition reported. */
internal sealed interface Recognized {
    data class Text(val text: String, val isFinal: Boolean) : Recognized
    data class Problem(val domain: String?, val code: Long, val description: String) : Recognized

    /** The microphone is gone, for example because a headset was unplugged. */
    data object Closed : Recognized
}

/** Listens through the microphone of [engine]. */
@OptIn(ExperimentalForeignApi::class)
internal class Ear(private val engine: AVAudioEngine) {
    private var reports: Channel<Recognized>? = null

    /** Ends listening, which then heard nothing more. */
    fun close() {
        reports?.trySend(Recognized.Closed)
    }

    suspend fun listen(language: String, onReady: (Boolean) -> Unit, onText: (String) -> Unit, onSound: (ByteArray) -> Unit): Heard {
        val supported = SFSpeechRecognizer.supportedLocales().mapNotNull { (it as? NSLocale)?.localeIdentifier }
        val locale = recognizerLocale(language, supported) ?: return Heard.Failed(notAvailable())
        val recognizer = SFSpeechRecognizer(locale = NSLocale(localeIdentifier = locale))
        if (!recognizer.isAvailable()) return Heard.Failed(notAvailable())
        val input = engine.inputNode
        val format = input.outputFormatForBus(0u)
        // Without a microphone the system would end the app.
        if (!engine.isRunning() || format.sampleRate == 0.0 || format.channelCount == 0u) return Heard.Failed(NO_MICROPHONE)
        val request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        request.requiresOnDeviceRecognition = recognizer.supportsOnDeviceRecognition
        val current = Channel<Recognized>(Channel.UNLIMITED)
        reports = current
        val task = recognizer.recognitionTaskWithRequest(request) { result, error ->
            if (result != null) current.trySend(Recognized.Text(result.bestTranscription.formattedString, result.isFinal()))
            if (error != null) current.trySend(error.toProblem())
        }
        val recorded = Channel<ByteArray>(Channel.UNLIMITED)
        val downsampler = Downsampler(format.sampleRate)
        // The system calls it on a thread of its own.
        input.installTapOnBus(0u, TAP_FRAMES, format) { buffer, _ ->
            if (buffer != null) {
                request.appendAudioPCMBuffer(buffer)
                buffer.floatChannelData?.get(0)?.let { samples ->
                    recorded.trySend(downsampler.convert(buffer.frameLength.toInt()) { samples[it] })
                }
            }
        }
        onReady(true)
        try {
            return coroutineScope {
                val listening = launch { for (pcm in recorded) onSound(pcm) }
                val heard = utterance(current, onText, request::endAudio)
                listening.cancel()
                if (heard is Heard.Words) heard.copy(isRecorded = true) else heard
            }
        } finally {
            reports = null
            input.removeTapOnBus(0u)
            task.cancel()
        }
    }

    private fun NSError.toProblem() = Recognized.Problem(domain, code, localizedDescription)

    private companion object {
        const val TAP_FRAMES = 1_024u
        const val NO_MICROPHONE = "There is no microphone right now."
        fun notAvailable() = "The ${currentDevice().model}'s speech recognition is not available for this language now. " +
            "Check the internet, or choose another language in the Live options."
    }
}

/**
 * The one of the [supported] locales that fits [language] best, or `null`. The language of a phone often
 * has a region nobody made a recognition for, such as English in Germany (`en-DE`), or names its script
 * (`zh-Hant-TW`). The recognition of `zh-HK` is for Cantonese, so it is not for `zh-Hans-HK`.
 */
internal fun recognizerLocale(language: String, supported: List<String>): String? {
    fun tag(locale: String) = locale.replace('_', '-').lowercase()
    val wanted = tag(language)
    val name = wanted.substringBefore('-')
    val same = supported.filter { tag(it).substringBefore('-') == name }.sorted()
    val region = wanted.substringAfterLast('-')
    val usual = listOf("$name-$name", "en-us", "zh-cn", "pt-br")
    return same.firstOrNull { tag(it) == wanted } ?: same.firstOrNull { "-hans" !in wanted && tag(it) == "$name-$region" }
        ?: same.firstOrNull { tag(it) in usual } ?: same.firstOrNull()
}

/** How long the user may pause within a sentence. iOS leaves that to the app. */
internal val PAUSE = 1_300.milliseconds

/** iOS ends a recognition after a minute, so silence starts a new one before that. */
internal val LONGEST_SILENCE = 50.seconds

/** How long the last, better version of the text may take. */
internal val FINAL_WAIT = 1_500.milliseconds
private const val NO_SPEECH_DOMAIN = "kAFAssistantErrorDomain"
private const val NO_SPEECH = 1110L

/** Reads one utterance from [reports]; [endAudio] asks for its final text. */
internal suspend fun utterance(
    reports: Channel<Recognized>,
    onText: (String) -> Unit,
    endAudio: () -> Unit,
    clock: TimeSource = TimeSource.Monotonic,
): Heard {
    var text = ""
    var hasEnded = false
    var deadline: TimeMark = clock.markNow() + LONGEST_SILENCE
    while (true) {
        val left = (-deadline.elapsedNow()).coerceAtLeast(Duration.ZERO)
        when (val report = withTimeoutOrNull(left) { reports.receive() }) {
            null -> {
                if (text.isEmpty() || hasEnded) return words(text)
                hasEnded = true
                endAudio()
                deadline = clock.markNow() + FINAL_WAIT
            }
            is Recognized.Text -> {
                if (report.text.isNotBlank() && report.text != text) {
                    text = report.text
                    if (!hasEnded) {
                        onText(text)
                        deadline = clock.markNow() + PAUSE
                    }
                }
                if (report.isFinal) return words(text)
            }
            is Recognized.Problem -> {
                val isSilence = report.domain == NO_SPEECH_DOMAIN && report.code == NO_SPEECH
                return if (text.isNotEmpty() || isSilence) words(text) else Heard.Failed(report.description)
            }
            Recognized.Closed -> return words(text)
        }
    }
}

private fun words(text: String): Heard = if (text.isBlank()) Heard.Nothing else Heard.Words(text)

/** 16-bit little-endian samples as the numbers from -1 to 1 the audio engine wants; `null` without any. */
@OptIn(ExperimentalForeignApi::class)
internal fun ByteArray.toBuffer(format: AVAudioFormat): AVAudioPCMBuffer? {
    val frames = size / 2
    if (frames == 0) return null
    val buffer = AVAudioPCMBuffer(pCMFormat = format, frameCapacity = frames.toUInt())
    val samples = buffer.floatChannelData?.get(0) ?: return null
    for (at in 0 until frames) {
        val sample = (this[2 * at + 1].toInt() shl 8) or (this[2 * at].toInt() and 0xFF)
        samples[at] = sample / 32_768f
    }
    buffer.frameLength = frames.toUInt()
    return buffer
}
