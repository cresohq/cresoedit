package dev.creso.edit.logic

import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.MessageRole

/** Whether this is a reply with text that no longer grows. It can be read aloud, copied, and shared. */
val ChatMessage.isFinishedReply: Boolean
    get() = role == MessageRole.Assistant && !isStreaming && text.isNotBlank()

/** Whether this reply has non-empty intermediate notes before its final answer. */
val ChatMessage.hasEarlierNotes: Boolean
    get() {
        val start = answerStart ?: return false
        if (start <= 0) return false
        val bytes = text.encodeToByteArray()
        return bytes.copyOfRange(0, start.coerceAtMost(bytes.size)).decodeToString().isNotBlank()
    }

/** Whether the text can be copied as a whole: finished replies and the user's own messages. */
val ChatMessage.canBeCopied: Boolean
    get() = isFinishedReply || (role == MessageRole.User && text.isNotBlank())

/**
 * Picks which finished assistant reply the floating read-aloud button should read:
 * at the end of the chat, the latest finished reply; when scrolled up, the finished reply
 * currently visible in the viewport, falling back to the last one before it or the latest overall.
 */
fun floatingReadTarget(
    messages: List<ChatMessage>,
    atEnd: Boolean,
    visibleIndices: IntRange?,
): ChatMessage? {
    if (atEnd) return messages.lastOrNull { it.isFinishedReply }
    if (visibleIndices != null && !visibleIndices.isEmpty()) {
        val start = visibleIndices.first.coerceIn(0, messages.size)
        val end = (visibleIndices.last + 1).coerceIn(start, messages.size)
        if (start < end) {
            messages.subList(start, end).lastOrNull { it.isFinishedReply }?.let { return it }
        }
        if (start > 0) {
            messages.subList(0, start).lastOrNull { it.isFinishedReply }?.let { return it }
        }
    }
    return messages.lastOrNull { it.isFinishedReply }
}
