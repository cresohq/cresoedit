package dev.creso.edit.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import dev.creso.edit.api.AgentPlan
import dev.creso.edit.api.InlineImage
import dev.creso.edit.api.QueuedPrompt
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.Notice
import dev.creso.edit.session.AppController
import dev.creso.edit.session.Computer
import dev.creso.edit.session.OpenChat

val LocalApp = staticCompositionLocalOf<AppController> { error("No app") }
val LocalNavigator = staticCompositionLocalOf<Navigator> { error("No navigator") }

/** What lies above the current screen. */
sealed interface Overlay {
    data object Settings : Overlay
    data object Computers : Overlay
    data object Usage : Overlay
    data object Licenses : Overlay
    data class License(val notice: Notice) : Overlay
    data object CallOptions : Overlay
    data class NewChat(val workspace: String) : Overlay
    data class Options(val chat: OpenChat) : Overlay
    data class Provider(val chat: OpenChat) : Overlay
    data class Account(val chat: OpenChat) : Overlay

    /** A plan to read; [chat] is set while it waits for an answer. */
    data class Plan(val plan: AgentPlan, val chat: OpenChat?) : Overlay
    data class EditQueued(val chat: OpenChat, val prompt: QueuedPrompt) : Overlay
    data class Rename(val computer: String) : Overlay
    data class RenameChat(val chat: ChatRef, val title: String, val maxLength: Int) : Overlay
    data class Confirm(
        val title: String,
        val text: String,
        val button: String,
        val dangerous: Boolean = false,
        val onConfirm: () -> Unit,
    ) : Overlay
}

/** Images on the full screen, starting with [index]. */
class ImageGallery(val images: List<InlineImage>, val index: Int)

/** Which overlay is open. Projects, tabs, and chats are part of the session instead. */
class Navigator {
    var overlay by mutableStateOf<Overlay?>(null)
        private set
    var gallery by mutableStateOf<ImageGallery?>(null)

    /** Open sheets. They cover the screen, so they show the toasts themselves. */
    var sheets by mutableIntStateOf(0)

    /** Address to pair again, or empty for a new computer; `null` while not pairing. */
    var pairing by mutableStateOf<String?>(null)

    fun open(next: Overlay) {
        overlay = next
    }

    fun close() {
        overlay = null
    }

    /** Closes [current], but not an overlay that was opened from it meanwhile. */
    fun close(current: Overlay) {
        if (overlay === current) overlay = null
    }

    /** Uncovers the screen, but keeps an overlay the user may have typed something into. */
    fun uncover() {
        gallery = null
        when (overlay) {
            is Overlay.NewChat, is Overlay.EditQueued, is Overlay.Rename, is Overlay.RenameChat, is Overlay.Plan -> Unit
            else -> close()
        }
    }

    fun pair(address: String = "") {
        overlay = null
        pairing = address
    }

    /** Pairs [computer] again. One without an address needs a new invitation. */
    fun pairAgain(computer: Computer) = pair(if (computer.isSmart) "" else computer.address)
}
