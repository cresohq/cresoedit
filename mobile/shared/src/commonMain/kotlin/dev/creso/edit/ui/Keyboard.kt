package dev.creso.edit.ui

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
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
    val tapped = pointerInput(focus) { detectTapGestures { focus.clearFocus() } }
    return if (onDrag) tapped.nestedScroll(remember(focus) { CloseOnDrag(focus) }) else tapped
}

private class CloseOnDrag(private val focus: FocusManager) : NestedScrollConnection {
    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (source == NestedScrollSource.UserInput && available.y != 0f) focus.clearFocus()
        return Offset.Zero
    }
}
