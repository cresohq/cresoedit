package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class ChatTitleTest {
    @Test
    fun aTitleIsOneLineOfLimitedLength() {
        for ((text, expected) in listOf(
            "Cart" to "Cart",
            "Cart rework" to "Cart ",
            "a\r\nb\nc" to "a b c",
            "👋👋👋👋👋👋" to "👋👋👋👋👋",
            "1234👋5" to "1234👋",
        )) {
            assertEquals(expected, ChatTitle.typed(text, 5), text)
        }
    }

    @Test
    fun aFullTitleIsRecognized() {
        for ((title, full) in listOf("" to false, "1234" to false, "12345" to true, "👋👋👋" to false, "1234👋" to true)) {
            assertEquals(full, ChatTitle.isFull(title, 5), title)
        }
    }

    @Test
    fun blankTextIsNoTitle() {
        assertNull(ChatTitle.toSave("  "))
        assertEquals("Cart", ChatTitle.toSave(" Cart "))
    }
}
