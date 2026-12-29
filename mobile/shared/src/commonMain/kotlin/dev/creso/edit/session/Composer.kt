package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ImageLimits
import dev.creso.edit.logic.SendGuard
import dev.creso.edit.logic.SentMessage
import kotlinx.datetime.LocalTime
import kotlin.time.Instant

/** What was taken out of the message field to be sent. */
class Outgoing(val text: String, val images: List<AttachedImage>)

/** The message field of one chat. It outlives the chat screen, so drafts and photos stay. */
class Composer(text: String = "") {
    var text by mutableStateOf(text)
        private set
    val images = mutableStateListOf<AttachedImage>()

    /** Time picked under "Plan for later", `null` while messages are sent at once. */
    var planTime by mutableStateOf<LocalTime?>(null)

    /** Set while the user rejects a plan of the chat and may say why. */
    var rejection by mutableStateOf<RejectionDraft?>(null)
        internal set

    /** Messages on their way that the computer has not confirmed yet. */
    var unconfirmed by mutableIntStateOf(0)

    /** The last message sent from here, to notice repeats. */
    var lastSent: SentMessage? = null

    /**
     * Set when sending emptied the field, until the next input: only then can a whole text that
     * appears at once be the keyboard writing back what was just sent.
     */
    private var clearedBySend = false

    /** What is kept when the system ends the app: also why a plan is rejected, unless that is on its way. */
    val draft: String get() = joinDraft(text, rejection?.takeIf { !it.sending }?.reason.orEmpty())

    val isEmpty: Boolean get() = text.isBlank() && images.isEmpty()

    /** Lets the user say why they reject the plan of [request], once an earlier rejection is through. */
    fun startRejection(request: String) {
        if (rejection?.sending != true) rejection = RejectionDraft(request)
    }

    fun cancelRejection() {
        if (rejection?.sending != true) rejection = null
    }

    /** Takes over what the user typed. */
    fun edit(typed: String, now: Instant) {
        text = if (clearedBySend && SendGuard.isRefill(lastSent, typed, now)) "" else typed
        clearedBySend = false
    }

    /** Adds pictures, or returns why they cannot be added. */
    fun attach(incoming: List<AttachedImage>): String? {
        val problem = ImageLimits.problem(images, incoming)
        if (problem == null) images.addAll(incoming)
        return problem
    }

    /** Adds content from outside after the draft, or returns why it does not fit; then nothing changes. */
    fun add(more: String, incoming: List<AttachedImage>): String? {
        attach(incoming)?.let { return it }
        text = joinDraft(text, more)
        clearedBySend = false
        return null
    }

    fun peek() = Outgoing(text.trim(), images.toList())

    /** Empties the field while its message is on the way. */
    fun take(): Outgoing {
        val outgoing = peek()
        text = ""
        images.clear()
        clearedBySend = true
        return outgoing
    }

    /** Puts a message back that was not sent, in front of what was typed meanwhile. */
    fun restore(outgoing: Outgoing) {
        clearedBySend = false
        text = joinDraft(outgoing.text, text)
        val restored = ImageLimits.restored(outgoing.images, images)
        images.clear()
        images.addAll(restored)
    }
}

/** Two parts of a message, with an empty line between them. */
internal fun joinDraft(first: String, second: String): String =
    listOf(first, second).filter { it.isNotBlank() }.joinToString("\n\n")
