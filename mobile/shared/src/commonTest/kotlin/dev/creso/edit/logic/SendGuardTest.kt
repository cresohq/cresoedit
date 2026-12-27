package dev.creso.edit.logic

import dev.creso.edit.api.ApiException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class SendGuardTest {
    private val dictated =
        "Ich glaube wir müssen mal allgemein ein richtiges werbevideo machen, wo man quasi von remote " +
            "steuern kann und ist dann noch auf einem Plattform verfügbar und äh weißt du wie ich meine"

    /** What dictation wrote back after Send: the same message without the filler word. */
    private val rewritten = dictated.replace("und äh weißt", "und weißt")
    private val start = Instant.fromEpochSeconds(1_000)

    @Test
    fun aDictationRewriteCountsAsTheSameMessage() {
        val sent = SentMessage(dictated, start)
        val repeatEnd = start + SendGuard.REPEAT_WINDOW
        val refillEnd = start + SendGuard.REFILL_WINDOW
        assertTrue(SendGuard.isSameMessage(dictated, rewritten))
        assertTrue(SendGuard.isLikelyRepeat(sent, rewritten, repeatEnd))
        assertFalse(SendGuard.isLikelyRepeat(sent, rewritten, repeatEnd + 1.milliseconds))
        assertTrue(SendGuard.isRefill(sent, rewritten, refillEnd))
        assertFalse(SendGuard.isRefill(sent, rewritten, refillEnd + 1.milliseconds))
    }

    @Test
    fun differentOrShortMessagesAreNeverHeldBack() {
        val other = "Und jetzt bitte noch die Tests für den Server schreiben"
        assertFalse(SendGuard.isLikelyRepeat(SentMessage(dictated, start), other, start))
        assertFalse(SendGuard.isLikelyRepeat(SentMessage("weiter", start), "weiter", start))
        assertFalse(SendGuard.isLikelyRepeat(null, dictated, start))
        assertFalse(SendGuard.isRefill(null, dictated, start))
    }

    @Test
    fun onlyRequestsWithoutAnAnswerCountAsUnanswered() {
        for (status in listOf(null, 503, 504)) assertTrue(ApiException("x", status).isUnanswered, "$status")
        for (status in listOf(400, 401, 409, 500)) assertFalse(ApiException("x", status).isUnanswered, "$status")
    }

    @Test
    fun everyMessageGetsItsOwnId() {
        assertNotEquals(SendGuard.newRequestId(), SendGuard.newRequestId())
    }

    @Test
    fun anUnansweredSendIsRepeated() = runTest {
        var calls = 0
        SendGuard.sendWithRetry {
            calls += 1
            if (calls < 3) throw ApiException("No answer", null)
        }
        assertEquals(3, calls)
        assertEquals(4_000, currentTime)
    }

    @Test
    fun aRefusedSendIsNotRepeated() = runTest {
        var calls = 0
        val error = assertFailsWith<ApiException> {
            SendGuard.sendWithRetry {
                calls += 1
                throw ApiException("offline", 409)
            }
        }
        assertEquals("offline", error.message)
        assertEquals(1, calls)
    }

    @Test
    fun aSendThatNeverGetsAnAnswerFailsInTheEnd() = runTest {
        var calls = 0
        assertFailsWith<ApiException> {
            SendGuard.sendWithRetry {
                calls += 1
                throw ApiException("No answer", null)
            }
        }
        assertEquals(3, calls)
    }
}
