package dev.creso.edit.ui

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager

/**
 * Closes the on-screen keyboard with a tap next to the text field, on phones that have no button or
 * gesture for it. With [onDrag] scrolling closes it too; not for an area with a text field that
 * scrolls itself.
 */
@Composable
fun Modifier.closesKeyboard(onDrag: Boolean = false): Modifier {
    if (LocalApp.current.platform.canCloseKeyboard) return this
    val focus = LocalFocusManager.current
    val keyboard = WindowInsets.ime
    val density = LocalDensity.current
    // Without the keyboard the focus may belong to selected text, which must stay selected.
    val closing = remember(focus, keyboard, density) {
        CloseKeyboard { if (keyboard.getBottom(density) > 0) focus.clearFocus() }
    }
    val tapped = pointerInput(closing) { detectTapGestures { closing.close() } }
    return if (onDrag) tapped.nestedScroll(closing) else tapped
}

private class CloseKeyboard(val close: () -> Unit) : NestedScrollConnection {
    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (source == NestedScrollSource.UserInput && available.y != 0f) close()
        return Offset.Zero
    }
}
