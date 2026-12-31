package dev.creso.edit.logic

import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.MessageRole
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class ReadAloudLogicTest {
    @Test
    fun playbackProgressMapsPlayedBytesToSentences() {
        val progress = PlaybackProgress()
        assertNull(progress.sentenceAt(0L))
        progress.mark(0, listOf(50, 50, 50, 50))
        progress.sound(400_000)
        progress.mark(4, listOf(100, 100))
        progress.sound(200_000)
        progress.finishStream()

        assertEquals(0, progress.sentenceAt(0L))
        assertEquals(1, progress.sentenceAt(110_000L))
        assertEquals(2, progress.sentenceAt(250_000L))
        assertEquals(3, progress.sentenceAt(390_000L))
        assertEquals(4, progress.sentenceAt(400_000L))
        assertEquals(5, progress.sentenceAt(550_000L))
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
