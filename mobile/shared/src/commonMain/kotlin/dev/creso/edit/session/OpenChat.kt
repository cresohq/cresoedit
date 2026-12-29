package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ChatDetail
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.live.ChatRef
import dev.creso.edit.live.DecodedChat

/** Something that runs for one entry of a strip, so its buttons wait. */
enum class PromptAction { Send, Steer, Remove }

/** The chat on screen. */
class OpenChat(val ref: ChatRef, listed: ChatSummary?, val composer: Composer, jumpTo: Int? = null) {
    /** Index of the message to scroll to once the chat is loaded. */
    var jumpTo by mutableStateOf(jumpTo)

    /** The chat as the computer sent it last; live updates build on it. */
    internal var decoded: DecodedChat? = null
        private set

    /** Grows with every live update, so a slower full load does not overwrite a newer state. */
    internal var revision = 0

    /** `null` until the chat is loaded. */
    var detail by mutableStateOf<ChatDetail?>(null)
        internal set

    /** Why the chat could not be loaded. */
    var loadError by mutableStateOf<String?>(null)
        internal set

    /** What the chat list knew, for the top bar while the chat loads. */
    private var listed by mutableStateOf(listed)

    val summary: ChatSummary? get() = detail?.summary ?: listed

    /** Requests that run right now, by the ID of their queued or planned message. */
    val queueActions = mutableStateMapOf<Long, PromptAction>()
    val scheduledActions = mutableStateMapOf<Long, PromptAction>()

    /** Background tasks (by ID) and wake-ups (by time) that were asked to stop. */
    val stoppingTasks = mutableStateMapOf<String, Boolean>()
    var cancellingWakeupAt by mutableStateOf<Long?>(null)
        internal set
    var cancellingUsageLimit by mutableStateOf(false)
        internal set
    var restoring by mutableStateOf(false)
        internal set

    /** The setup changes an agent proposes, with what the user checked. */
    var setup by mutableStateOf<SetupChoice?>(null)
        private set

    /** Unfolded parts of messages (thinking, tool calls, long texts). */
    val expanded = mutableStateMapOf<String, Boolean>()

    fun toggle(key: String) {
        if (expanded.remove(key) == null) expanded[key] = true
    }

    internal fun show(next: DecodedChat) {
        decoded = next
        detail = next.detail
        loadError = null
        val head = next.detail.head
        val proposal = head.pendingSetup
        // An update of the same proposal keeps what the user checked.
        if (setup?.proposal != proposal) setup = proposal?.let(::SetupChoice)
        val tasks = head.backgroundTasks.mapTo(mutableSetOf()) { it.id }
        stoppingTasks.keys.filter { it !in tasks }.forEach { stoppingTasks.remove(it) }
        if (head.summary.backgroundWakeup?.atSecs != cancellingWakeupAt) cancellingWakeupAt = null
        if (head.summary.usageLimitContinueAtSecs == null) cancellingUsageLimit = false
    }

    /** Changes the summary until the next update from the computer, also while the chat loads. */
    internal fun showSummary(change: (ChatSummary) -> ChatSummary) {
        listed = listed?.let(change)
        showLocally { it.copy(head = it.head.copy(summary = change(it.head.summary))) }
    }

    /** Changes what is shown until the next update from the computer. */
    internal fun showLocally(change: (ChatDetail) -> ChatDetail) {
        detail = detail?.let(change)
    }
}
