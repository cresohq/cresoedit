package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.CallConversation
import dev.creso.edit.session.ComputerSession

/** Starts a Live conversation or goes on with a saved one. */
@Composable
fun CallsSheet(session: ComputerSession, onClose: () -> Unit) {
    val app = LocalApp.current
    val navigator = LocalNavigator.current
    var saved by remember { mutableStateOf<List<CallConversation>?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(session) {
        try {
            saved = session.api.callConversations()
        } catch (error: ApiException) {
            problem = error.message
        }
    }
    fun call(conversation: String?) {
        val computer = app.selected ?: return
        onClose()
        app.calls.open(computer, session, conversation)
    }
    val running = app.calls.current?.takeIf { app.calls.isRunning }?.conversation
    Sheet("Live", onClose, actions = {
        IconAction(Icons.Sliders, "Live options", { navigator.open(Overlay.CallOptions) })
    }) {
        FilledAction("New Conversation", { call(null) }, Modifier.fillMaxWidth(), icon = Icons.Live)
        val list = saved
        when {
            problem != null -> Banner(problem.orEmpty())
            list == null -> Muted("Loading conversations…")
            list.isEmpty() -> Muted("Your conversations appear here, so you can go on with them later.")
            else -> {
                Heading("Continue")
                for (conversation in list) {
                    ConversationRow(conversation, conversation.id == running, { call(conversation.id) }) {
                        navigator.open(confirmDelete(session, navigator, conversation))
                    }
                }
            }
        }
    }
}

private fun confirmDelete(session: ComputerSession, navigator: Navigator, conversation: CallConversation) = Overlay.Confirm(
    "Delete Conversation?", "“${conversation.title}” is deleted on the computer. The chats it started stay.",
    "Delete", dangerous = true,
) {
    session.request {
        session.api.deleteCallConversation(conversation.id)
        navigator.open(Overlay.Calls)
    }
}

@Composable
private fun ConversationRow(conversation: CallConversation, isRunning: Boolean, onCall: () -> Unit, onDelete: () -> Unit) {
    val times = LocalApp.current.times
    Row(
        Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(CardShape)
            .background(if (isRunning) Creso.colors.accent.soft() else Creso.colors.elevated)
            .clickable(onClickLabel = if (isRunning) "Return to the call" else "Call", role = Role.Button, onClick = onCall)
            .padding(start = 12.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(conversation.title, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
            val state = if (isRunning) "In this call" else times.day(conversation.updatedAtSecs)
            Muted(listOf(conversation.agent, state).filter { it.isNotEmpty() }.joinToString(" · "))
        }
        if (!isRunning) IconAction(Icons.Trash, "Delete ${conversation.title}", onDelete, tint = Creso.colors.muted)
    }
}
