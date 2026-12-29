package dev.creso.edit.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.Workspace
import dev.creso.edit.live.ChatRef
import dev.creso.edit.session.AppController
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.ComputerStatus
import dev.creso.edit.session.IncomingShares
import dev.creso.edit.session.SharedContent
import kotlinx.coroutines.launch

/** Asks which chat gets what another app shared. Closing it drops the content. */
@Composable
fun ShareSheet(app: AppController) {
    val shared = app.incoming.current ?: return
    // Set while the agent for a new chat is chosen.
    var newChatIn by remember(app.session) { mutableStateOf<String?>(null) }
    var checking by remember { mutableStateOf(false) }
    Sheet(
        if (newChatIn == null) "Share to a Chat" else "Share to a New Chat",
        app.incoming::cancel,
        subtitle = "You can edit the message before you send it.",
        // Below the list, so that it is seen wherever the list was scrolled to.
        footer = {
            shared.problem?.let { Banner(it, Modifier.padding(top = 8.dp)) }
            if (checking) Muted("Asking the computer…", Modifier.padding(top = 8.dp))
        },
    ) {
        Preview(app.incoming, shared)
        if (shared.isStarting) {
            CircularProgressIndicator(color = Creso.colors.accent)
            Muted("Starting the new chat…")
            return@Sheet
        }
        val computer = app.selected ?: return@Sheet
        if (newChatIn == null && app.computers.size > 1) {
            Select(
                "Computer", app.computers.map { Choice(it.id, it.name) }, computer.id, app::select,
                hint = "Another computer ends the Live call.".takeIf { app.calls.isRunning },
            )
        }
        val session = app.session
        val status = app.status(computer)
        val workspace = newChatIn
        when {
            status == ComputerStatus.Revoked -> RevokedState(computer, Modifier)
            session == null || !session.isLoaded || status != ComputerStatus.Connected ->
                ConnectingState(app, computer, status, Modifier)
            workspace != null -> NewChatTarget(app, session, workspace, shared) { newChatIn = null }
            else -> ChatTargets(app, session, shared, checking, { checking = it }) { newChatIn = it }
        }
    }
}

@Composable
private fun Preview(incoming: IncomingShares, shared: SharedContent) {
    if (shared.text.isNotEmpty()) {
        Card { Text(shared.text.take(PREVIEW_CHARS), maxLines = 3, overflow = TextOverflow.Ellipsis) }
    }
    PendingImages(shared.images, incoming::remove)
    if (shared.isReading) Muted("Reading the images…")
}

/** The chats of a project and the way to a new one. */
@Composable
private fun ChatTargets(
    app: AppController,
    session: ComputerSession,
    shared: SharedContent,
    checking: Boolean,
    onChecking: (Boolean) -> Unit,
    onNewChat: (workspace: String) -> Unit,
) {
    val navigator = LocalNavigator.current
    val scope = rememberCoroutineScope()
    var picked by remember(session) { mutableStateOf(session.selectedWorkspace) }
    val workspaces = session.workspaces
    val workspace: Workspace? = workspaces.find { it.id == picked } ?: workspaces.firstOrNull()
    if (workspace == null) {
        EmptyState("No open or pinned CresoEdit projects found.")
        return
    }
    LaunchedEffect(session, workspace.id) { session.reload(workspace.id) }

    fun pick(ref: ChatRef) {
        if (checking || shared.isReading) return
        onChecking(true)
        scope.launch {
            try {
                if (!app.incoming.fits(session, ref)) return@launch
            } finally {
                onChecking(false)
            }
            leaveScreens(app, session, navigator) { app.incoming.deliver(session, ref) }
        }
    }

    Select("Project", workspaces.map { Choice(it.id, it.name) }, workspace.id, { picked = it })
    FilledAction("New Chat", { onNewChat(workspace.id) }, Modifier.fillMaxWidth(), enabled = !checking && !shared.isReading, icon = Icons.Plus)
    val chats = session.chats[workspace.id]?.active
    when {
        chats == null -> CircularProgressIndicator(color = Creso.colors.accent)
        chats.isEmpty() -> Muted("No active chats in this project.")
        else -> for (chat in IncomingShares.targets(chats)) {
            ChatCard(chat, selected = false, archived = false) { pick(ChatRef(workspace.id, chat.chatId)) }
        }
    }
}

@Composable
private fun NewChatTarget(app: AppController, session: ComputerSession, workspace: String, shared: SharedContent, onBack: () -> Unit) {
    val navigator = LocalNavigator.current
    WithNewChatForm(session, workspace) { form ->
        NewChatAgent(form)
        FilledAction("Start Chat", {
            val request = form.request()
            if (request != null) {
                leaveScreens(app, session, navigator) { app.incoming.startChat(session, workspace, request, form::remember) }
            }
        }, Modifier.fillMaxWidth(), enabled = !shared.isReading)
    }
    QuietAction("Choose Another Chat", onBack, Modifier.fillMaxWidth())
}

/**
 * Makes room for a chat, then calls [then]: asks before that discards a changed routine, and leaves
 * the screen of a Live call, which goes on.
 */
private fun leaveScreens(app: AppController, session: ComputerSession, navigator: Navigator, then: () -> Unit) {
    fun go() {
        navigator.close()
        navigator.gallery = null
        navigator.pairing = null
        app.calls.hide()
        then()
    }
    val form = session.routineForm
    if (form == null) go() else leaveRoutineForm(form, navigator, ::go)
}

private const val PREVIEW_CHARS = 300
