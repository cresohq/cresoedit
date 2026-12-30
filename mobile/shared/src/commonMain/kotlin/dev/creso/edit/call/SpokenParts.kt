package dev.creso.edit.call

import dev.creso.edit.platform.Heard

/** One sentence of the user that several microphones heard, because a headset came or went meanwhile. */
class SpokenParts(private val onText: (String) -> Unit) {
    private var before = ""
    private var now = ""
    private var isAllRecorded = true

    /** Whether the app records what the current microphone hears. */
    var isRecorded = true

    /** Whether another microphone was used before, no matter what it heard. */
    var isContinued = false
        private set

    /** Whether an earlier microphone already heard a part. */
    val hasEarlierPart: Boolean get() = before.isNotEmpty()

    /** Whether the current microphone heard something. */
    val isGoingOn: Boolean get() = now.isNotEmpty()

    /** The current microphone understood [text] so far. */
    fun heard(text: String) {
        now = text
        onText(with(text))
    }

    /** Another microphone goes on. */
    fun cut() {
        isContinued = true
        if (now.isBlank()) return
        before = with(now)
        now = ""
        isAllRecorded = isAllRecorded && isRecorded
    }

    /** The whole sentence, now that the last microphone ended with [last]. */
    fun end(last: Heard): Heard = when {
        last is Heard.Words -> Heard.Words(with(last.text), last.isRecorded && isAllRecorded)
        before.isEmpty() -> last
        else -> Heard.Words(before, isAllRecorded)
    }

    private fun with(text: String) = if (before.isEmpty()) text else "$before $text"
}
