package dev.creso.edit.session

import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.MessageRole
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class TextActionsTest {
    private val clipboard = TestClipboard()
    private val sharing = TestSharing()
    private val toasts = Toasts()
    private val actions = TextActions(clipboard, sharing, toasts)
    private val reply = ChatMessage(1, MessageRole.Assistant, "**Done**\n\n- `a.kt`\n", thinking = "Hm")

    private fun shown() = toasts.items.map { it.text }

    @Test
    fun theAppConfirmsCopyingOnlyWhenTheSystemDoesNot() {
        assertTrue(actions.copy(reply))
        assertEquals(reply.text, clipboard.text)
        clipboard.confirmsCopy = true
        assertFalse(actions.copy(reply))
        assertEquals(emptyList(), shown())
    }

    @Test
    fun aTextThatThePhoneRefusesIsNotConfirmed() {
        clipboard.works = false
        sharing.works = false
        assertFalse(actions.copy(reply))
        actions.share(reply)
        assertEquals(listOf(TextActions.NOT_COPIED, TextActions.NOT_SHARED), shown())
    }
}
