package dev.creso.edit.logic

import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.MessageRole
import kotlin.test.Test
import kotlin.test.assertEquals

class MessageTextTest {
    @Test
    fun finishedRepliesAndOwnMessagesWithTextCanBeCopied() {
        val reply = ChatMessage(1, MessageRole.Assistant, "Done")
        val own = ChatMessage(2, MessageRole.User, "Do it")
        class Case(val name: String, val message: ChatMessage, val copied: Boolean, val shared: Boolean)
        val cases = listOf(
            Case("a finished reply", reply, copied = true, shared = true),
            Case("a reply that still grows", reply.copy(isStreaming = true), copied = false, shared = false),
            Case("a reply of tool calls only", reply.copy(text = " \n", thinking = "Hm"), copied = false, shared = false),
            Case("an own message", own, copied = true, shared = false),
            Case("an own message of pictures only", own.copy(text = ""), copied = false, shared = false),
            Case("a notice", ChatMessage(3, MessageRole.System, "Stopped"), copied = false, shared = false),
        )
        for (case in cases) {
            assertEquals(case.copied, case.message.canBeCopied, "copying ${case.name}")
            assertEquals(case.shared, case.message.isFinishedReply, "sharing ${case.name}")
        }
    }
}
