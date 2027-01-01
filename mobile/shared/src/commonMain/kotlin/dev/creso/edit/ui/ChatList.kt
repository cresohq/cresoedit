package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.ChatStatus
import dev.creso.edit.logic.StatusKind
import dev.creso.edit.logic.archiveNeedsConfirm
import dev.creso.edit.logic.backgroundHeader
import dev.creso.edit.logic.chatStatus
import dev.creso.edit.logic.staysInPlace
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.ComputerSession

/** Active or archived chats; `null` while they load. */
@Composable
fun ChatList(session: ComputerSession, chats: List<ChatSummary>?, archived: Boolean) {
    if (chats == null) {
        Column(Modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            CircularProgressIndicator(color = Creso.colors.accent)
        }
        return
    }
    if (chats.isEmpty()) {
        EmptyState(if (archived) "No archived chats in this project." else "No active chats yet. Tap New Chat to start one.")
        return
    }
    val actions = remember(session) { ChatActions(session) }
    val navigator = LocalNavigator.current
    val openRow = remember { mutableStateOf<String?>(null) }
    val list = rememberLazyListState()
    KeepPlace(list, chats.map { it.chatId })
    LazyColumn(Modifier.fillMaxSize(), list, contentPadding = ListPadding, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(chats, key = { it.chatId }) { chat ->
            val ref = ChatRef(chat.workspaceId, chat.chatId)
            val selected = session.openChat?.ref == ref
            if (archived) {
                ChatCard(chat, selected, archived = true) { session.openChat(ref) }
                return@items
            }
            val confirm = archiveNeedsConfirm(chat)
            val archive = {
                if (confirm) navigator.open(confirmArchive(BUSY_ARCHIVE) { actions.archive(chat) }) else actions.archive(chat)
            }
            val markLabel = chat.marked?.let { if (it) "Remove mark" else "Mark" }
            val mark = { actions.setMarked(ref, chat.marked != true) }
            val rename = renameEntry(session, navigator, chat)
            var menuOpen by remember { mutableStateOf(false) }
            SwipeRow(
                key = chat.chatId,
                openRow = openRow,
                modifier = Modifier.animateItem(),
                staysOnArchive = confirm,
                onArchive = archive,
                markLabel = markLabel,
                onMark = mark,
                onRename = rename?.onClick,
            ) { shape ->
                ChatCard(chat, selected, archived = false, shape, onLongClick = { menuOpen = true }) { session.openChat(ref) }
                val entries = listOfNotNull(
                    rename,
                    markLabel?.let { ChatMenuEntry(it, if (chat.marked == true) Icons.BookmarkFilled else Icons.Bookmark, mark) },
                    ChatMenuEntry("Archive", Icons.Archive, archive),
                )
                ChatMenu(menuOpen, entries) { menuOpen = false }
            }
        }
    }
}

/** Keeps the top of the list in view when a chat moves there, which happens whenever an agent works. */
@Composable
private fun KeepPlace(list: LazyListState, rows: List<String>) {
    val shown = remember { mutableListOf<String>() }
    SideEffect {
        // Asking for a place would stop a scroll under the finger.
        if (!list.isScrollInProgress && staysInPlace(shown, rows, list.firstVisibleItemIndex)) {
            list.requestScrollToItem(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset)
        }
        shown.clear()
        shown.addAll(rows)
    }
}

fun confirmArchive(text: String, onConfirm: () -> Unit) =
    Overlay.Confirm("Archive Chat?", text, "Archive", onConfirm = onConfirm)

private const val BUSY_ARCHIVE =
    "This chat still has work running or waiting. Archiving stops it and moves the conversation to the project's archive."

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ChatCard(
    chat: ChatSummary,
    selected: Boolean,
    archived: Boolean,
    shape: Shape = CardShape,
    onLongClick: (() -> Unit)? = null,
    onClick: () -> Unit,
) {
    val times = LocalApp.current.times
    val border = when {
        selected -> Creso.colors.accent
        chat.needsApproval && !archived -> Creso.colors.warn
        else -> Creso.colors.border
    }
    Column(
        Modifier.fillMaxWidth().clip(shape).background(Creso.colors.surface).border(1.dp, border, shape)
            .combinedClickable(onLongClickLabel = onLongClick?.let { "More actions" }, onLongClick = onLongClick, onClick = onClick)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (chat.marked == true && !archived) Icon(Icons.BookmarkFilled, "Marked", Modifier.size(16.dp), Creso.colors.accent)
            Text(
                chat.title.ifEmpty { "Untitled chat" }, Modifier.weight(1f),
                fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
            if (!archived) StatusPill(chatStatus(chat, chat.needsApproval))
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Chip(chat.providerLabel)
            chat.selectedModel?.let { Chip(it) }
            Muted("${chat.messageCount} msg")
            if (!archived) {
                chat.usageLimitContinueAtSecs?.let { Badge("Continues ${times.day(it)}", Creso.colors.warn) }
                BackgroundBadge(chat)
            }
        }
        val error = chat.lastError
        if (error != null && (archived || chat.usageLimitContinueAtSecs == null)) {
            Text(error, color = Creso.colors.danger, style = MaterialTheme.typography.bodySmall, maxLines = 3, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
private fun BackgroundBadge(chat: ChatSummary) {
    val count = chat.backgroundTaskCount
    if (count == 0 && chat.backgroundWakeup == null) return
    Row(
        Modifier.semantics(mergeDescendants = true) { contentDescription = backgroundHeader(count) },
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(if (count == 0) Icons.Clock else Icons.Terminal, null, Modifier.size(14.dp), Creso.colors.accent)
        if (count > 0) Muted(count.toString())
    }
}

@Composable
fun StatusPill(status: ChatStatus) {
    val color: Color = when (status.kind) {
        StatusKind.Idle -> Creso.colors.muted
        StatusKind.Working, StatusKind.Background -> Creso.colors.accent
        StatusKind.Connecting, StatusKind.Approval -> Creso.colors.warn
        StatusKind.Error -> Creso.colors.danger
    }
    Row(
        Modifier.clip(CardShape).background(color.soft()).padding(horizontal = 8.dp, vertical = 3.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Dot(color, size = 7)
        Text(status.label, color = color, style = MaterialTheme.typography.labelMedium, maxLines = 1)
    }
}
