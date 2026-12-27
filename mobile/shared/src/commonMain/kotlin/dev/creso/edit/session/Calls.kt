package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.call.CallChoice
import dev.creso.edit.call.CallStatus
import dev.creso.edit.call.LiveCall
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
    private var computer: String? = null

    val isRunning: Boolean get() = current?.let { it.status != CallStatus.Ended } == true

    /**
     * Calls [computer] to go on with the saved [conversation], or to begin a new one. There is one call at a time:
     * another one that runs ends, and its conversation stays saved.
     */
    fun open(computer: Computer, session: ComputerSession, conversation: String? = null) {
        val isInIt = isRunning && conversation != null && current?.conversation == conversation
        if (!isInIt) {
            onOpen()
            current?.hangUp()
            this.computer = computer.id
            val call = LiveCall(
                scope, platform.callAudio, session.openCall, platform.networkChanges, choice(computer.id), conversation,
                onStarted = { started -> choose(computer.id) { it.copy(voices = started.voices) } },
            )
            current = call
            call.start()
        }
        isShown = true
    }

    /** Leaves the screen of the call. A running call goes on. */
    fun hide() {
        isShown = false
        if (!isRunning) current = null
    }

    /** Shows a call that was hidden. */
    fun show() {
        isShown = current != null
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
