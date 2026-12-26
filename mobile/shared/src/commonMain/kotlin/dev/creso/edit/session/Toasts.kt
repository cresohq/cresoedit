package dev.creso.edit.session

import androidx.compose.runtime.mutableStateListOf

enum class ToastKind { Info, Success, Approval, Error }

class Toast(val text: String, val kind: ToastKind, val action: (() -> Unit)?)

/** Short messages at the edge of the screen. Showing and hiding them is up to the UI. */
class Toasts {
    val items = mutableStateListOf<Toast>()

    fun show(text: String, kind: ToastKind = ToastKind.Info, action: (() -> Unit)? = null) {
        if (items.size >= MAX_SHOWN) items.removeAt(0)
        items.add(Toast(text, kind, action))
    }

    fun error(text: String) = show(text, ToastKind.Error)

    fun dismiss(toast: Toast) {
        items.remove(toast)
    }

    private companion object {
        const val MAX_SHOWN = 4
    }
}
