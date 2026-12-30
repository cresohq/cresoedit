package dev.creso.edit.session

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Instant

class ComposerTest {
    private fun composer(textWithCaret: String): Composer {
        val caret = textWithCaret.indexOf('|')
        val typed = TextFieldValue(textWithCaret.replace("|", ""), TextRange(caret))
        return Composer().apply { edit(typed, Instant.fromEpochSeconds(1)) }
    }

    @Test
    fun dictatedTextStandsApartFromItsNeighbours() {
        val cases = mapOf(
            "|" to "said|",
            "before|" to "before said|",
            "before |" to "before said|",
            "before\n|" to "before\nsaid|",
            "|after" to "said| after",
            "one|two" to "one said| two",
            "one |, two" to "one said|, two",
            "one| two" to "one said| two",
        )
        for ((before, after) in cases) {
            val composer = composer(before)
            composer.insert(" said ")
            val caret = composer.input.selection.max
            assertEquals(after, composer.text.replaceRange(caret, caret, "|"), before)
        }
    }

    @Test
    fun aDictatedMessageStaysOneWhenItIsCorrected() {
        val composer = Composer()
        composer.insert("fix the text")
        composer.type("fix the test")
        val outgoing = composer.take()
        assertTrue(outgoing.isDictated)
        assertFalse(composer.take().isDictated, "the next one is typed")
        composer.restore(outgoing)
        assertTrue(composer.take().isDictated)
        composer.insert("no")
        composer.type("")
        composer.type("typed")
        assertFalse(composer.take().isDictated, "nothing of it is left")
    }
}
