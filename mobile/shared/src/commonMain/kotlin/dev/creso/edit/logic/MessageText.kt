package dev.creso.edit.logic

import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.MessageRole

/** Whether this is a reply with text that no longer grows. It can be read aloud, copied, and shared. */
val ChatMessage.isFinishedReply: Boolean
    get() = role == MessageRole.Assistant && !isStreaming && text.isNotBlank()

/** Whether the text can be copied as a whole: finished replies and the user's own messages. */
val ChatMessage.canBeCopied: Boolean
    get() = isFinishedReply || (role == MessageRole.User && text.isNotBlank())
