package dev.creso.edit.logic

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.coerceIn
import androidx.compose.ui.unit.dp
import dev.creso.edit.platform.DeviceKind

/**
 * How wide the chat list is next to the open chat, in a window of [windowWidth]. On the iPad it takes up
 * to 60 dp more for long titles, but only what the chat does not need.
 */
fun sidebarWidth(device: DeviceKind, windowWidth: Dp): Dp =
    if (device == DeviceKind.IPad) (windowWidth - CHAT_FIRST).coerceIn(SIDEBAR, WIDE_SIDEBAR) else SIDEBAR

private val SIDEBAR = 380.dp
private val WIDE_SIDEBAR = 440.dp

/** The chat gets this much before the list grows. */
private val CHAT_FIRST = 580.dp
