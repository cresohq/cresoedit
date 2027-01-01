package dev.creso.edit.logic

import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.MessageRole
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class ReadAloudLogicTest {
    @Test
    fun playbackProgressMapsPlayedBytesToSentences() {
        val progress = PlaybackProgress()
        assertNull(progress.sentenceAt(0L))
        assertFalse(progress.isKnown)
        progress.mark(0, listOf(50, 50, 50, 50), 100)
        progress.sound(400_000)
        progress.mark(4, listOf(100, 100), 100)
        progress.sound(200_000)
        progress.finishStream()

        // Right after a sentence began, the one before it may still be heard.
        for ((played, sentence) in listOf(0 to 0, 110_000 to 0, 150_000 to 1, 250_000 to 2, 390_000 to 3, 400_000 to 4, 510_000 to 4, 550_000 to 5)) {
            assertEquals(sentence, progress.sentenceAt(played.toLong()), "after $played bytes")
        }
    }

    /** Measured with the voice of CresoEdit, in English and German. */
    @Test
    fun aPassageThatIsStillBeingMadeNeverSkipsASentence() {
        val measured = listOf(Triple(100, 2_950, "de"), Triple(100, 3_830, "en"), Triple(75, 5_100, "en"), Triple(50, 6_080, "de"), Triple(200, 1_480, "de"))
        for ((tempo, bytesPerLetter, language) in measured) {
            val progress = PlaybackProgress()
            val sentence = 60 * bytesPerLetter
            for (passage in 0..1) {
                progress.mark(passage * 8, List(8) { 60 }, tempo)
                for (made in 1..8) {
                    progress.sound(sentence)
                    val heard = (passage * 8 + made) * sentence - 1_000
                    val estimate = assertNotNull(progress.sentenceAt(heard.toLong()))
                    val actual = passage * 8 + made - 1
                    // Once a passage was heard, the voice is known.
                    val earliest = if (passage == 0) actual - 3 else actual - 1
                    assertTrue(estimate in earliest..actual, "$language at $tempo %: $estimate instead of $actual")
                }
            }
        }
    }

    @Test
    fun floatingReadTargetPicksLatestAtBottomAndVisibleWhenScrolledUp() {
        val messages = listOf(
            ChatMessage(id = 1, role = MessageRole.User, text = "hi"),
            ChatMessage(id = 2, role = MessageRole.Assistant, text = "first reply"),
            ChatMessage(id = 3, role = MessageRole.User, text = "next"),
            ChatMessage(id = 4, role = MessageRole.Assistant, text = "notes.\n\nfinal.", answerStart = 8),
            ChatMessage(id = 5, role = MessageRole.Assistant, text = "streaming…", isStreaming = true),
        )
        assertEquals(4L, floatingReadTarget(messages, atEnd = true, visibleIndices = 3..4)?.id)
        assertEquals(2L, floatingReadTarget(messages, atEnd = false, visibleIndices = 0..1)?.id)
        assertEquals(2L, floatingReadTarget(messages, atEnd = false, visibleIndices = 2..2)?.id)
        assertNull(floatingReadTarget(messages.take(1), atEnd = true, visibleIndices = 0..0))
    }

    @Test
    fun earlierNotesChecksNonBlankPrefixBeforeAnswerStart() {
        assertFalse(ChatMessage(id = 1, role = MessageRole.Assistant, text = "Done.", answerStart = 0).hasEarlierNotes)
        assertFalse(ChatMessage(id = 2, role = MessageRole.Assistant, text = "   Done.", answerStart = 3).hasEarlierNotes)
        assertFalse(ChatMessage(id = 3, role = MessageRole.Assistant, text = "Old.", answerStart = null).hasEarlierNotes)
        assertTrue(ChatMessage(id = 4, role = MessageRole.Assistant, text = "Prüfe…\n\nFertig.", answerStart = 10).hasEarlierNotes)
    }
}
