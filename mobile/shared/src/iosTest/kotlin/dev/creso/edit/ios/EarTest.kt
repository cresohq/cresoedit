package dev.creso.edit.ios

import dev.creso.edit.platform.Heard
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.get
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.testTimeSource
import platform.AVFAudio.AVAudioFormat
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

@OptIn(ExperimentalCoroutinesApi::class)
class EarTest {
    private val reports = Channel<Recognized>(Channel.UNLIMITED)
    private val shown = mutableListOf<String>()

    private fun text(text: String, isFinal: Boolean = false) {
        reports.trySend(Recognized.Text(text, isFinal))
    }

    @Test
    fun aPauseEndsTheSentence() = runTest {
        var hasEnded = false
        val heard = async {
            utterance(reports, shown::add, {
                hasEnded = true
                text("Start the tests.", isFinal = true)
            }, testTimeSource)
        }
        delay(5_000)
        text("start")
        delay(1_000)
        text("start the test")
        // Saying the same again is no news.
        delay(1_000)
        text("start the test")
        assertEquals(Heard.Words("Start the tests."), heard.await())
        assertEquals(6_000 + PAUSE.inWholeMilliseconds, currentTime)
        assertEquals(listOf("start", "start the test"), shown)
        assertEquals(true, hasEnded)
    }

    @Test
    fun withoutAFinalTextTheLastOneCounts() = runTest {
        text("yes")
        assertEquals(Heard.Words("yes"), utterance(reports, shown::add, {}, testTimeSource))
        assertEquals((PAUSE + FINAL_WAIT).inWholeMilliseconds, currentTime)
    }

    @Test
    fun silenceAndProblemsAreToldApart() = runTest {
        assertEquals(Heard.Nothing, utterance(reports, shown::add, {}, testTimeSource))
        reports.trySend(Recognized.Problem("kAFAssistantErrorDomain", 1110, "No speech detected"))
        assertEquals(Heard.Nothing, utterance(reports, shown::add, {}, testTimeSource))
        reports.trySend(Recognized.Problem("kLSRErrorDomain", 201, "Siri and Dictation are disabled"))
        assertEquals(Heard.Failed("Siri and Dictation are disabled"), utterance(reports, shown::add, {}, testTimeSource))
        text("go on")
        reports.trySend(Recognized.Closed)
        assertEquals(Heard.Words("go on"), utterance(reports, shown::add, {}, testTimeSource))
    }

    @Test
    fun aRegionWithoutRecognitionUsesTheUsualOne() {
        val supported = listOf("en-GB", "de-AT", "de_DE", "en-US", "pt-BR", "fr-CA", "fr-FR", "nb-NO", "ja-JP", "zh-CN", "zh-HK", "zh-TW")
        val expected = mapOf(
            "de-AT" to "de-AT", "de-DE" to "de_DE", "de" to "de_DE", "de-LU" to "de_DE", "en-DE" to "en-US",
            "fr-CH" to "fr-FR", "pt-PT" to "pt-BR", "nb" to "nb-NO", "fil-PH" to null,
            "ja-DE" to "ja-JP", "zh-Hans-CN" to "zh-CN", "zh-Hant-TW" to "zh-TW", "zh-Hans-DE" to "zh-CN",
            "zh-Hans-HK" to "zh-CN", "zh-Hant-HK" to "zh-HK",
        )
        for ((language, locale) in expected) assertEquals(locale, recognizerLocale(language, supported), language)
    }

    @OptIn(ExperimentalForeignApi::class)
    @Test
    fun soundIsConverted() {
        val format = AVAudioFormat(standardFormatWithSampleRate = 24_000.0, channels = 1u)
        val buffer = assertNotNull(byteArrayOf(0, 0, 0, 64, 0, -128, -1, -1).toBuffer(format))
        assertEquals(4u, buffer.frameLength)
        val samples = assertNotNull(buffer.floatChannelData?.get(0))
        assertEquals(listOf(0f, 0.5f, -1f, -1 / 32_768f), (0 until 4).map { samples[it] })
        assertNull(byteArrayOf(1).toBuffer(format))
    }
}
