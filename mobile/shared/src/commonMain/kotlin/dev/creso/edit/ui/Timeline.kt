package dev.creso.edit.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.ChatDetail
import dev.creso.edit.api.ChatMessage
import dev.creso.edit.logic.floatingReadTarget
import dev.creso.edit.logic.hasEarlierNotes
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.Reply

/** Whether the messages stay at the end while new text arrives. */
@Stable
class FollowState(following: Boolean = true) {
    var following by mutableStateOf(following)
}

/** The messages. Only rows on screen exist, and an update draws only the messages it changed. */
@Composable
fun Timeline(
    session: ComputerSession,
    chat: OpenChat,
    detail: ChatDetail,
    actions: ChatActions,
    follow: FollowState,
    allowsApprovals: Boolean,
) {
    val list = rememberLazyListState(chat.jumpTo ?: 0)
    val head = detail.head
    val connecting = head.queueItems.find { it.id == head.connectingPromptId }
    val error = head.summary.lastError?.takeIf { head.summary.usageLimitContinueAtSecs == null }
    val keys = remember(detail.messages) { rowKeys(detail.messages) }
    val rows = detail.messages.size + (if (connecting != null) 1 else 0) + (if (error != null) 1 else 0)
    if (rows == 0) {
        EmptyState("Send a message below to start chatting.")
        return
    }
    val pending = head.pendingPlan != null
    val showTimes = LocalApp.current.appearance.messageTimes
    val scroll = remember(list, follow) { FollowScroll(list, follow) }
    KeepAtEnd(list, follow, rows)
    JumpToMessage(chat, list, follow, detail.messages.lastIndex)
    Box(Modifier.fillMaxSize()) {
        LazyColumn(
            Modifier.fillMaxSize().nestedScroll(scroll),
            list,
            contentPadding = PaddingValues(horizontal = LocalChatInset.current, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            itemsIndexed(
                detail.messages,
                key = { index, _ -> keys[index] },
                contentType = { _, message -> message.role },
            ) { _, message ->
                MessageRow(chat, message, head.summary.providerLabel, showTimes, pending && allowsApprovals, follow)
            }
            if (connecting != null) item("connecting") { ConnectingMessage(chat, connecting, actions) }
            if (error != null) item("error") { Banner(error) }
        }
        val atEnd by remember(list) { derivedStateOf { !list.canScrollForward } }
        if (!atEnd && !follow.following) {
            FilledAction(
                "Latest", { follow.following = true },
                Modifier.align(Alignment.BottomCenter).padding(8.dp), icon = Icons.Down,
            )
        }
        val app = LocalApp.current
        if (session.me?.readAloud == true && app.reading.state?.reply?.chat != chat.ref) {
            val target by remember(list, detail.messages) {
                derivedStateOf {
                    val indices = list.layoutInfo.visibleItemsInfo.map { it.index }.filter { it < detail.messages.size }
                    val visible = if (indices.isEmpty()) null else indices.min()..indices.max()
                    floatingReadTarget(detail.messages, atEnd = !list.canScrollForward, visibleIndices = visible)
                }
            }
            target?.let { replyMessage ->
                FloatingReadButton(Modifier.align(Alignment.BottomEnd).padding(horizontal = LocalChatInset.current, vertical = 12.dp)) {
                    app.reading.read(session.api, Reply(chat.ref, replyMessage.id), onlyAnswer = true, hasEarlierNotes = replyMessage.hasEarlierNotes)
                }
            }
        }
    }
}

@Composable
private fun FloatingReadButton(modifier: Modifier, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        modifier = modifier.size(48.dp),
        shape = CircleShape,
        color = Creso.colors.elevated,
        contentColor = Creso.colors.text,
        border = BorderStroke(1.dp, Creso.colors.border),
        shadowElevation = 3.dp,
    ) {
        Box(contentAlignment = Alignment.Center) {
            Icon(Icons.Speaker, "Read aloud", Modifier.size(22.dp))
        }
    }
}

/** IDs of the messages as list keys; a repeated ID would crash the list, so it gets its place. */
private fun rowKeys(messages: List<ChatMessage>): List<Any> {
    val seen = mutableSetOf<Long>()
    return messages.mapIndexed { index, message -> if (seen.add(message.id)) message.id else "repeat:$index" }
}

/** Scrolls to the end while following: with new text, and when the keyboard shrinks the list. */
@Composable
private fun KeepAtEnd(list: LazyListState, follow: FollowState, rows: Int) {
    if (follow.following && !list.isScrollInProgress) {
        SideEffect { list.requestScrollToItem(rows - 1, END) }
    }
    LaunchedEffect(list, follow, rows) {
        snapshotFlow { follow.following && list.canScrollForward && !list.isScrollInProgress }
            .collect { behind -> if (behind) list.scrollToItem(rows - 1, END) }
    }
}

/** Shows the message a search found, once its chat is loaded. */
@Composable
private fun JumpToMessage(chat: OpenChat, list: LazyListState, follow: FollowState, last: Int) {
    val target = chat.jumpTo ?: return
    LaunchedEffect(target) {
        follow.following = false
        try {
            list.scrollToItem(target.coerceIn(0, last.coerceAtLeast(0)))
            if (!list.canScrollForward) follow.following = true
        } finally {
            chat.jumpTo = null
        }
    }
}

/** An offset behind the end of every message; the list stops at its end. */
private const val END = 1_000_000

/** Scrolling back stops following; reaching the end again resumes it. */
private class FollowScroll(private val list: LazyListState, private val follow: FollowState) : NestedScrollConnection {
    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        if (consumed.y > 0) {
            follow.following = false
        } else if (consumed.y < 0 || available.y < 0) {
            if (!list.canScrollForward) follow.following = true
        }
        return Offset.Zero
    }
}
