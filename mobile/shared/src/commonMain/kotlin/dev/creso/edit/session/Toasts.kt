package dev.creso.edit.session

import androidx.compose.runtime.mutableStateListOf

enum class ToastKind { Info, Success, Approval, Error }

/** [opensScreen]: the action shows another screen, so a form on top of it has to go first. */
class Toast(val text: String, val kind: ToastKind, val opensScreen: Boolean, val action: (() -> Unit)?)

/** Short messages at the edge of the screen. Showing and hiding them is up to the UI. */
class Toasts {
    val items = mutableStateListOf<Toast>()

    fun show(text: String, kind: ToastKind = ToastKind.Info, opensScreen: Boolean = false, action: (() -> Unit)? = null) {
        if (items.size >= MAX_SHOWN) items.removeAt(0)
        items.add(Toast(text, kind, opensScreen, action))
    }

    fun error(text: String) = show(text, ToastKind.Error)

    fun dismiss(toast: Toast) {
        items.remove(toast)
    }

    private companion object {
        const val MAX_SHOWN = 4
    }
}
