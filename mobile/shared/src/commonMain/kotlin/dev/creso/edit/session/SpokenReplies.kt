package dev.creso.edit.session

import dev.creso.edit.api.ChatDetail
import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.MessageRole
import dev.creso.edit.api.RunState
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.Times
import dev.creso.edit.logic.hasEarlierNotes
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Instant

/**
 * Reads the answers to dictated messages aloud. It follows such a message through the queue to the end of
 * its turn, only while its chat is on screen: what happened meanwhile is not read later.
 */
class SpokenReplies(
    private val reading: ReadingAloud,
    private val settings: Appearances,
    private val times: Times,
    private val isOnScreen: () -> Boolean,
    /** Whether the user speaks, so that nothing may sound. */
    private val isListening: () -> Boolean,
) {
    /** A dictated message whose answer the user waits for. */
    private class Asked(val session: ComputerSession, val chat: ChatRef, var text: String, detail: ChatDetail, var expires: Instant) {
        /** The message is a later one. */
        val after = detail.messages.maxOfOrNull { it.id } ?: -1
        val queuedBefore = detail.head.queueItems.mapTo(mutableSetOf()) { it.id }

        /** Where it waits in the queue. */
        var item: Long? = null
        var message: Long? = null

        /** The user did not see the chat since its last state. */
        var isAway = false
    }

    private val waiting = mutableListOf<Asked>()

    /** Questions of agents that the user knows of. */
    private val known = mutableSetOf<String>()

    /** The dictated message [text] is on its way to [chat]. Call the result when it did not arrive. */
    fun sent(session: ComputerSession, chat: OpenChat, text: String): () -> Unit {
        // The user may have left the chat and come back since.
        val open = session.openChat?.takeIf { it.ref == chat.ref }
        val detail = (open ?: chat).detail
        if (!settings.readReplies || detail == null) return {}
        val asked = Asked(session, chat.ref, text, detail, times.now() + ARRIVES_WITHIN)
        asked.isAway = open == null || !isOnScreen()
        waiting += asked
        known += questions(detail.head)
        return { waiting -= asked }
    }

    /** The user left the chat or the app. */
    fun left() = waiting.forEach { it.isAway = true }

    /** The app no longer has [session]. */
    fun forget(session: ComputerSession) {
        waiting.removeAll { it.session === session }
    }

    /** The computer sent a new state of the open [chat]. */
    fun shown(session: ComputerSession, chat: OpenChat) {
        if (waiting.isEmpty() || !isOnScreen()) return
        val detail = chat.detail ?: return
        val here = waiting.filter { it.session === session && it.chat == chat.ref }
        if (here.isEmpty()) return
        val isNew = known.addAll(questions(detail.head))
        var needsUser = isNew && here.any { !it.isAway }
        for (asked in here) {
            val wasAway = asked.isAway
            asked.isAway = false
            find(asked, detail)
            when (val outcome = outcome(asked, detail)) {
                Outcome.Open -> continue
                Outcome.None -> Unit
                Outcome.Failed -> needsUser = needsUser || !wasAway
                is Outcome.Answer -> if (!wasAway) read(session, Reply(chat.ref, outcome.message), outcome.hasEarlierNotes)
            }
            waiting -= asked
        }
        if (waiting.isEmpty()) known.clear()
        if (needsUser && settings.readReplies && !isListening()) reading.signal()
    }

    private fun questions(head: ChatHead): List<String> =
        listOfNotNull(head.pendingPermission?.requestId, head.pendingPlan?.requestId, head.pendingSetup?.requestId)

    /** Finds the message in the queue or in the chat. */
    private fun find(asked: Asked, detail: ChatDetail) {
        if (asked.message != null) return
        val queue = detail.head.queueItems
        val item = asked.item
        val taken = waiting.filter { it !== asked && it.session === asked.session && it.chat == asked.chat }
        if (item == null) {
            asked.item = queue.find { queued ->
                queued.id !in asked.queuedBefore && queued.text.trim() == asked.text && taken.none { it.item == queued.id }
            }?.id
        } else {
            // The user may change it there.
            queue.find { it.id == item }?.let { asked.text = it.text.trim() }
        }
        if (asked.item != null && queue.any { it.id == asked.item }) {
            // After the queue, an agent may take its time to accept a message into its running turn.
            asked.expires = times.now() + STEERED_WITHIN
            return
        }
        asked.message = detail.messages.find { message ->
            message.id > asked.after && message.role == MessageRole.User && message.text.trim() == asked.text &&
                taken.none { it.message == message.id }
        }?.id
        if (asked.message != null) asked.expires = times.now() + ARRIVES_WITHIN
    }

    private sealed interface Outcome {
        data object Open : Outcome

        /** The turn ended without an answer, or the message is gone. */
        data object None : Outcome
        data object Failed : Outcome
        data class Answer(val message: Long, val hasEarlierNotes: Boolean) : Outcome
    }

    private fun outcome(asked: Asked, detail: ChatDetail): Outcome {
        val id = asked.message ?: return if (times.now() > asked.expires) Outcome.None else Outcome.Open
        var isNoted = false
        for (message in detail.messages.dropWhile { it.id != id }.drop(1)) {
            when {
                message.role == MessageRole.System -> isNoted = true
                // A turn that was stopped says so; without that, the message went into the running turn.
                message.role == MessageRole.User -> if (isNoted) return Outcome.None
                message.answerStart != null -> return Outcome.Answer(message.id, message.hasEarlierNotes)
            }
        }
        val state = detail.summary.runState
        return when {
            state.isBusy -> Outcome.Open
            state == RunState.Error -> Outcome.Failed
            // Its turn is about to start.
            detail.messages.lastOrNull()?.id == id && times.now() <= asked.expires -> Outcome.Open
            else -> Outcome.None
        }
    }

    private fun read(session: ComputerSession, reply: Reply, hasEarlierNotes: Boolean) {
        if (!settings.readReplies || isListening()) return
        if (session.me?.readAloud == true) {
            reading.readAnswer(session.api, reply, hasEarlierNotes)
        } else {
            reading.tellOnce(TURN_ON)
        }
    }

    companion object {
        private val ARRIVES_WITHIN = 1.minutes
        private val STEERED_WITHIN = 10.minutes
        const val TURN_ON = "To hear the replies to dictated messages, open CresoEdit on the computer and turn on " +
            "Read replies aloud in Settings → Speech."
    }
}
