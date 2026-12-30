package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.call.CallChoice
import dev.creso.edit.call.CallStatus
import dev.creso.edit.call.LiveCall
import dev.creso.edit.live.ChatRef
import dev.creso.edit.platform.Platform
import kotlinx.coroutines.CoroutineScope

/** The Live call of the app: there is at most one, and nothing of it exists before the first. */
class Calls(
    private val platform: Platform,
    private val scope: CoroutineScope,
    /** A call begins and needs the sound of the phone. */
    private val onOpen: () -> Unit = {},
) {
    var current by mutableStateOf<LiveCall?>(null)
        private set

    /** Whether the call covers the other screens. It goes on when it does not. */
    var isShown by mutableStateOf(false)
        private set

    /** Counts how often the user came back to the call from outside of the app. */
    var returns by mutableIntStateOf(0)
        private set
    private var computer: String? = null

    val isRunning: Boolean get() = current?.let { it.status != CallStatus.Ended } == true

    /**
     * Goes on with [chat] by voice, or shows the call that already runs with it. There is one call at a time:
     * one with another chat ends, and that chat goes on without it.
     */
    fun open(computer: Computer, session: ComputerSession, chat: ChatRef) {
        if (!isIn(computer, chat)) {
            onOpen()
            current?.hangUp()
            this.computer = computer.id
            val call = LiveCall(
                scope, platform.callAudio, session.openCall, platform.networkChanges, choice(computer.id), chat,
                onStarted = { started -> choose(computer.id) { it.copy(voices = started.voices) } },
            )
            current = call
            call.start()
        }
        isShown = true
    }

    /** Whether a call runs with [chat] on [computer]. */
    fun isIn(computer: Computer, chat: ChatRef): Boolean =
        isRunning && this.computer == computer.id && current?.chat == chat

    /** Leaves the screen of the call. A running call goes on. */
    fun hide() {
        isShown = false
        if (!isRunning) current = null
    }

    /** Shows a call that was hidden. */
    fun show() {
        isShown = current != null
    }

    /** Shows the call, also when something else covers it: the user chose it outside of the app. */
    fun returnTo() {
        if (current == null) return
        show()
        returns += 1
    }

    /** Ends the call with [computer], because its computer is no longer the selected one. */
    fun endFor(computer: String) {
        if (this.computer != computer) return
        current?.hangUp()
        hide()
    }

    fun choice(computer: String): CallChoice = CallChoice.load(platform.settings, computer)

    /** Changes what the next call with [computer] starts with. */
    fun choose(computer: String, change: (CallChoice) -> CallChoice) =
        CallChoice.save(platform.settings, computer, change(choice(computer)))

    fun forget(computer: String) {
        endFor(computer)
        CallChoice.save(platform.settings, computer, null)
    }
}
