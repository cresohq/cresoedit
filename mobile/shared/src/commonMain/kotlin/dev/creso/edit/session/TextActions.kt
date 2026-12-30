package dev.creso.edit.session

import dev.creso.edit.api.ChatMessage
import dev.creso.edit.platform.Clipboard
import dev.creso.edit.platform.DeviceKind
import dev.creso.edit.platform.Sharing

/** Hands text to the phone. Of a message it is what was written: Markdown, without thinking and tool calls. */
class TextActions(
    private val clipboard: Clipboard,
    private val sharing: Sharing,
    private val toasts: Toasts,
    private val device: DeviceKind,
) {
    /** Returns whether the app has to show that [message] was copied, because the system does not. */
    fun copy(message: ChatMessage): Boolean = copy(message.text) && !clipboard.confirmsCopy

    /** Returns whether [text] was copied. */
    fun copy(text: String): Boolean {
        val copied = clipboard.copy(text)
        if (!copied) toasts.error(notCopied(device))
        return copied
    }

    fun share(message: ChatMessage) {
        if (!sharing.share(message.text)) toasts.error(notShared(device))
    }

    companion object {
        fun notCopied(device: DeviceKind) = "The ${device.word} could not copy this text. It may be too long."
        fun notShared(device: DeviceKind) = "The ${device.word} could not share this text. It may be too long."
    }
}
