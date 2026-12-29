package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ChatDetail
import dev.creso.edit.api.MessageRole

/** Why the user rejects the plan of [requestId], while they type it and until the computer has it. */
class RejectionDraft(val requestId: String) {
    var text by mutableStateOf("")

    /** Whether the rejection is on its way, so nothing can be changed. */
    var sending by mutableStateOf(false)
        internal set

    /** Whether it was sent without an answer: it may have arrived. */
    internal var unconfirmed = false

    /** How often the chat showed the reason before it was sent: an earlier plan can have the same. */
    private var shownBefore = 0

    val reason: String get() = text.trim()

    internal fun startSending(detail: ChatDetail?) {
        // After a try without an answer, the reason may be in the chat because of it.
        if (!unconfirmed) shownBefore = detail?.let(::timesShown) ?: 0
        sending = true
    }

    /** Whether [detail] shows the reason that was sent, as a message or waiting to be one. */
    internal fun arrivedIn(detail: ChatDetail): Boolean = timesShown(detail) > shownBefore

    private fun timesShown(detail: ChatDetail): Int =
        detail.head.queueItems.count { it.text.trim() == reason } +
            detail.messages.count { it.role == MessageRole.User && it.text.trim() == reason }
}
