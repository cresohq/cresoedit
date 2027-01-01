package dev.creso.edit.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.ChatMessage
import dev.creso.edit.logic.floatingReadTarget
import dev.creso.edit.logic.hasEarlierNotes
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.Reply

/** As high and wide as the [ReadShortcut], so that its bar can keep the room free. */
internal val READ_SHORTCUT_SIZE = 48.dp

/**
 * Reads the reply on the screen, or the latest one at the end of the chat. It sits in a bar above the
 * messages, never on top of them: there is no place over the list where it would not cover text.
 */
@Composable
internal fun ReadShortcut(
    session: ComputerSession,
    chat: OpenChat,
    messages: List<ChatMessage>,
    list: LazyListState,
    modifier: Modifier = Modifier,
) {
    val app = LocalApp.current
    if (session.me?.readAloud != true || app.reading.state?.reply?.chat == chat.ref) return
    val target by remember(list, messages) {
        derivedStateOf {
            val indices = list.layoutInfo.visibleItemsInfo.map { it.index }.filter { it < messages.size }
            val visible = if (indices.isEmpty()) null else indices.min()..indices.max()
            floatingReadTarget(messages, atEnd = !list.canScrollForward, visibleIndices = visible)
        }
    }
    val reply = target ?: return
    Box(
        modifier.size(READ_SHORTCUT_SIZE).clip(CircleShape).clickable(role = Role.Button) {
            app.reading.read(session.api, Reply(chat.ref, reply.id), onlyAnswer = true, hasEarlierNotes = reply.hasEarlierNotes)
        },
        Alignment.Center,
    ) {
        Surface(
            Modifier.size(READ_CIRCLE_SIZE),
            CircleShape, Creso.colors.elevated, Creso.colors.text,
            border = BorderStroke(1.dp, Creso.colors.border),
        ) {
            Box(contentAlignment = Alignment.Center) { Icon(Icons.Speaker, "Read aloud", Modifier.size(20.dp)) }
        }
    }
}

/** What is drawn of it; the rest of its size is only for the finger. */
internal val READ_CIRCLE_SIZE = 38.dp
