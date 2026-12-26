package dev.creso.edit.logic

import dev.creso.edit.api.ApiException
import kotlinx.coroutines.delay
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlin.uuid.ExperimentalUuidApi
import kotlin.uuid.Uuid

/** A message sent from the message field. */
data class SentMessage(val text: String, val at: Instant)

/**
 * Guards against sending the same message twice (`web/send_guard.js`): voice typing can write a
 * message back into the field after Send emptied it, and a request whose answer is lost looks
 * failed although it arrived.
 */
object SendGuard {
    /** How long a sent message counts for the "Send again?" question. */
    val REPEAT_WINDOW: Duration = 2.minutes

    /** How long after sending a refill of the field with the same text is dropped. */
    val REFILL_WINDOW: Duration = 15.seconds

    /** Waits before retrying a request that got no answer. */
    val RETRY_WAITS: List<Duration> = listOf(1.seconds, 3.seconds)

    /** Messages shorter than this (normalized) are never treated as an accidental copy. */
    private const val MIN_REPEAT_CHARS = 20

    /** Share of matching words from which two messages count as the same. */
    private const val SAME_MESSAGE_RATIO = 0.9

    /** Lowercase words without punctuation, the form both messages are compared in. */
    fun words(text: String): List<String> = buildList {
        val word = StringBuilder()
        for (char in text.lowercase()) {
            // Surrogates belong to letters or emoji outside the basic plane: keep them together.
            if (char.isLetterOrDigit() || char.isSurrogate()) {
                word.append(char)
            } else if (word.isNotEmpty()) {
                add(word.toString())
                word.clear()
            }
        }
        if (word.isNotEmpty()) add(word.toString())
    }

    /** Whether sending [text] at [now] repeats [sent] closely enough to ask first. */
    fun isLikelyRepeat(sent: SentMessage?, text: String, now: Instant): Boolean =
        sent != null && now - sent.at <= REPEAT_WINDOW && isSameMessage(sent.text, text)

    /** Whether field content appearing at [now] is the just-sent message written back. */
    fun isRefill(sent: SentMessage?, text: String, now: Instant): Boolean =
        sent != null && now - sent.at <= REFILL_WINDOW && isSameMessage(sent.text, text)

    fun isSameMessage(first: String, second: String): Boolean {
        val a = words(first)
        val b = words(second)
        if (a.joinToString(" ").length < MIN_REPEAT_CHARS) return false
        if (b.joinToString(" ").length < MIN_REPEAT_CHARS) return false
        return 1 - wordDistance(a, b).toDouble() / maxOf(a.size, b.size) >= SAME_MESSAGE_RATIO
    }

    /** Word-level edit distance. */
    private fun wordDistance(a: List<String>, b: List<String>): Int {
        var previous = IntArray(b.size + 1) { it }
        for (i in 1..a.size) {
            val current = IntArray(b.size + 1)
            current[0] = i
            for (j in 1..b.size) {
                val cost = if (a[i - 1] == b[j - 1]) 0 else 1
                current[j] = minOf(previous[j] + 1, current[j - 1] + 1, previous[j - 1] + cost)
            }
            previous = current
        }
        return previous[b.size]
    }

    @OptIn(ExperimentalUuidApi::class)
    fun newRequestId(): String = Uuid.random().toString()

    /**
     * Runs [send] and repeats it while it fails without an answer. Every attempt must reuse one
     * request ID, so the computer ignores the repeat of a request that did arrive.
     */
    suspend fun sendWithRetry(send: suspend () -> Unit) {
        for (wait in RETRY_WAITS) {
            try {
                return send()
            } catch (error: ApiException) {
                if (!error.isUnanswered) throw error
                delay(wait)
            }
        }
        send()
    }
}
