package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.ContextChip
import dev.creso.edit.api.MessageRole
import dev.creso.edit.api.QueuedPrompt
import dev.creso.edit.logic.GroupedCalls
import dev.creso.edit.logic.canBeCopied
import dev.creso.edit.logic.hasEarlierNotes
import dev.creso.edit.logic.isFinishedReply
import dev.creso.edit.logic.isLongMessage
import dev.creso.edit.logic.isShowable
import dev.creso.edit.logic.messageAuthor
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.Reply
import kotlinx.coroutines.delay

private val BubbleShape = RoundedCornerShape(14.dp)

/** Unfolds and folds parts of a message. Unfolding stops following, so the tapped part stays. */
class Unfolding(private val chat: OpenChat, private val follow: FollowState) {
    fun isOpen(key: String): Boolean = chat.expanded[key] == true

    fun toggle(key: String) {
        if (!isOpen(key)) follow.following = false
        chat.toggle(key)
    }
}

/** One message with its thinking, tool calls, subagents, plan, and text. */
@Composable
fun MessageRow(
    chat: OpenChat,
    message: ChatMessage,
    chatProvider: String,
    showTime: Boolean,
    canAnswerPlan: Boolean,
    follow: FollowState,
) {
    val fromUser = message.role == MessageRole.User
    val unfolding = remember(chat, follow) { Unfolding(chat, follow) }
    Column(
        Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(6.dp),
        horizontalAlignment = if (fromUser) Alignment.End else Alignment.Start,
    ) {
        if (message.role != MessageRole.System) Author(chat, message, chatProvider, showTime)
        ContextChips(message.contextChips)
        if (message.thinking.isNotBlank()) {
            Foldable("${message.id}:thinking", unfolding, { Text("💭 Thinking", color = Creso.colors.muted) }) {
                Text(message.thinking, color = Creso.colors.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
        if (message.toolCalls.isNotEmpty()) {
            val grouped = remember(message.toolCalls) { GroupedCalls.of(message.toolCalls) }
            ToolCalls(message.id, grouped, unfolding)
        }
        message.plan?.let { PlanCard(it, chat.takeIf { canAnswerPlan }) }
        if (message.text.isNotBlank()) {
            when (message.role) {
                MessageRole.User -> UserText(message, unfolding)
                MessageRole.Assistant -> SelectionContainer { MarkdownView(message.text, Modifier.fillMaxWidth()) }
                MessageRole.System -> SelectionContainer { Muted(message.text) }
            }
        }
    }
}

@Composable
private fun Author(chat: OpenChat, message: ChatMessage, chatProvider: String, showTime: Boolean) {
    val times = LocalApp.current.times
    // As high as its buttons from the start, so that nothing moves when a reply is finished.
    Row(Modifier.heightIn(min = ACTION_HEIGHT), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Text(
            messageAuthor(message.role == MessageRole.User, message.provider, chatProvider),
            Modifier.weight(1f, fill = false),
            color = Creso.colors.muted, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.labelMedium,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        val time = if (showTime) times.message(message.createdAtSecs) else ""
        if (time.isNotEmpty()) Text(time, color = Creso.colors.muted, style = MaterialTheme.typography.labelSmall)
        if (message.canBeCopied) MessageActions(chat, message)
    }
}

/** What can be done with the whole text of a message. Nothing is prepared before a tap. */
@Composable
private fun MessageActions(chat: OpenChat, message: ChatMessage) {
    val texts = LocalApp.current.texts
    Row {
        if (message.isFinishedReply) ReadAloudButton(Reply(chat.ref, message.id), message.hasEarlierNotes)
        CopyMessageButton(message)
        if (message.isFinishedReply) SmallAction(Icons.Share, "Share reply", { texts.share(message) })
    }
}

@Composable
private fun CopyMessageButton(message: ChatMessage) {
    val texts = LocalApp.current.texts
    var copied by remember { mutableStateOf(false) }
    if (copied) {
        LaunchedEffect(Unit) {
            delay(COPIED_TIME)
            copied = false
        }
    }
    val label = if (message.role == MessageRole.User) "Copy message" else "Copy reply"
    // One button in both states, so that screen readers stay on it and say that it copied.
    SmallAction(
        if (copied) Icons.Check else Icons.Copy, if (copied) "Copied" else label, { copied = texts.copy(message) },
        if (copied) Modifier.semantics { liveRegion = LiveRegionMode.Polite } else Modifier,
        if (copied) Creso.colors.accent else Creso.colors.muted,
    )
}

@Composable
private fun ReadAloudButton(reply: Reply, hasEarlierNotes: Boolean) {
    val app = LocalApp.current
    val session = app.session ?: return
    val state = app.reading.state?.takeIf { it.reply == reply }
    val isPlaying = state?.playing == true
    val isPaused = state != null && !state.playing
    if (state == null && session.me?.readAloud != true) return
    val (icon, label) = when {
        isPlaying -> Icons.Pause to "Pause reading"
        isPaused -> Icons.Play to "Resume reading"
        else -> Icons.Speaker to "Read aloud"
    }
    SmallAction(
        icon, label, { app.reading.toggle(session.api, reply, hasEarlierNotes) },
        tint = if (state != null) Creso.colors.accent else Creso.colors.muted,
    )
}

/** Lower than an [IconAction], so that it does not push the text down; the touch area is larger than it looks. */
@Composable
private fun SmallAction(
    icon: ImageVector,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tint: Color = Creso.colors.muted,
) {
    Box(
        modifier.size(36.dp, ACTION_HEIGHT).clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button, onClick = onClick),
        Alignment.Center,
    ) { Icon(icon, label, Modifier.size(18.dp), tint) }
}

private val ACTION_HEIGHT = 24.dp

@Composable
private fun UserText(message: ChatMessage, unfolding: Unfolding) {
    val key = "${message.id}:user"
    val long = remember(message.text) { isLongMessage(message.text) }
    val open = !long || unfolding.isOpen(key)
    UserBubble(message.text, if (open) Int.MAX_VALUE else COLLAPSED_LINES)
    if (long) ShowMore(open) { unfolding.toggle(key) }
}

/** Sits close under the bubble. A `TextButton` would add the empty space of its 48 dp minimum height. */
@Composable
private fun ShowMore(open: Boolean, onToggle: () -> Unit) {
    Text(
        if (open) "Show less" else "Show more",
        Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button, onClick = onToggle)
            .padding(horizontal = 14.dp, vertical = 2.dp),
        color = MaterialTheme.colorScheme.primary,
        style = MaterialTheme.typography.labelLarge,
    )
}

private const val COLLAPSED_LINES = 5

@Composable
private fun UserBubble(text: String, maxLines: Int) {
    SelectionContainer {
        Text(
            text,
            Modifier.widthIn(max = 560.dp).clip(BubbleShape).background(Creso.colors.userBubble).padding(horizontal = 14.dp, vertical = 10.dp),
            color = Creso.colors.onUserBubble,
            maxLines = maxLines,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ContextChips(chips: List<ContextChip>) {
    if (chips.isEmpty()) return
    val images = remember(chips) { chips.mapNotNull { chip -> chip.image?.takeIf { it.isShowable() } } }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for (chip in chips) if (!chip.image.isShowable()) Chip(chip.label.ifEmpty { chip.path })
        images.forEachIndexed { index, image -> Thumbnail(image, images, index) }
    }
}

/** The message that starts the agent. It can still be changed or taken back. */
@Composable
fun ConnectingMessage(chat: OpenChat, item: QueuedPrompt, actions: ChatActions) {
    val navigator = LocalNavigator.current
    val busy = item.sending || item.id in chat.queueActions
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.End) {
        Text("You · Connecting to agent…", color = Creso.colors.muted, style = MaterialTheme.typography.labelMedium)
        if (item.attachmentCount > 0) Chip(attachmentsLabel(item.attachmentCount))
        if (item.text.isNotEmpty()) UserBubble(item.text, COLLAPSED_LINES)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            QuietAction("Edit", { navigator.open(Overlay.EditQueued(chat, item)) }, enabled = !busy)
            QuietAction(if (item.id in chat.queueActions) "Removing…" else "Remove", { actions.removeQueued(chat, item.id) }, enabled = !busy)
        }
    }
}

fun attachmentsLabel(count: Int): String = if (count == 1) "1 attachment" else "$count attachments"

/** A box whose content shows after a tap on its first line. */
@Composable
fun Foldable(key: String, unfolding: Unfolding, summary: @Composable () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val open = unfolding.isOpen(key)
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(Creso.colors.surface)) {
        Box(
            Modifier.fillMaxWidth().clickable(onClickLabel = if (open) "Collapse" else "Expand") { unfolding.toggle(key) }
                .padding(horizontal = 12.dp, vertical = 10.dp),
        ) { summary() }
        if (open) {
            SelectionContainer {
                Column(
                    Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 12.dp),
                    Arrangement.spacedBy(8.dp),
                    content = content,
                )
            }
        }
    }
}
