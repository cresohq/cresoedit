package dev.creso.edit.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.LongState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.ChatDetail
import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.logic.ChatSwitch
import dev.creso.edit.logic.Usage
import dev.creso.edit.logic.UsageLevel
import dev.creso.edit.logic.chatStatus
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.ComputerStatus
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.Suggestions
import kotlinx.coroutines.delay

/** Keeps the status, messages, prompts and composer aligned in both layouts. */
internal val LocalChatInset = staticCompositionLocalOf { 12.dp }

/** The open chat: messages, what waits for an answer, and the message field. */
@Composable
internal fun ChatScreen(session: ComputerSession, chat: OpenChat, sidebar: Sidebar?) {
    val app = LocalApp.current
    val actions = remember(session) { ChatActions(session) }
    val follow = remember(chat) { FollowState(following = chat.jumpTo == null) }
    val list = rememberLazyListState(chat.jumpTo ?: 0)
    val suggestions = remember(session, chat) { Suggestions(session, chat) }
    val detail = chat.detail
    val status = app.selected?.let(app::status)
    BoxWithConstraints(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).imePadding()) {
        // A phone held sideways, with its keyboard open.
        val tight = maxHeight < TIGHT_HEIGHT
        // The list for `/` and `@` needs the room more than what else can wait.
        val picks = suggestions.isOpen
        val crowded = tight || picks && maxHeight < LIST_NEEDS_HEIGHT
        Column(Modifier.fillMaxSize()) {
            if (!tight || !picks) ChatTopBar(session, chat, actions, sidebar) {
                // The bar below has it otherwise. The list for `/` and `@` leaves no room for messages to read.
                if (tight && detail != null) ReadShortcut(session, chat, detail.messages, list)
            }
            if (status != null && status != ComputerStatus.Connected) app.selected?.let { OfflineBanner(app, it, status) }
            if (detail == null) {
                ChatLoading(session, chat, Modifier.weight(1f))
                return@Column
            }
            if (!crowded) InfoBar(session, chat, detail, list)
            HorizontalDivider(color = Creso.colors.border)
            // The message field below gets its height first, so that the strips never push it off the screen.
            Column(Modifier.weight(1f)) {
                Box(Modifier.weight(1f).closesKeyboard(onDrag = true)) { Timeline(chat, detail, actions, list, follow, session.allowsApprovals) }
                ChatStrips(session, chat, detail.head, actions, follow)
            }
            if (detail.summary.archived) {
                Column(Modifier.fillMaxWidth().padding(horizontal = LocalChatInset.current, vertical = 12.dp), Arrangement.spacedBy(8.dp)) {
                    ReadingStrip(session, chat.ref)
                    FilledAction(
                        if (chat.restoring) "Restoring…" else "Restore Chat to Active",
                        { actions.restore(chat) },
                        Modifier.fillMaxWidth(), enabled = !chat.restoring,
                    )
                }
            } else {
                MessageField(session, chat, detail.head, actions, follow, suggestions, crowded)
            }
        }
    }
}

private val TIGHT_HEIGHT = 240.dp
private val LIST_NEEDS_HEIGHT = 420.dp

@Composable
private fun ChatLoading(session: ComputerSession, chat: OpenChat, modifier: Modifier) {
    val problem = chat.loadError
    Column(modifier.fillMaxWidth().padding(24.dp), Arrangement.spacedBy(12.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        if (problem == null) {
            CircularProgressIndicator(color = Creso.colors.accent)
        } else {
            EmptyState(problem)
            FilledAction("Try Again", session::retryChat)
        }
    }
}

@Composable
private fun ChatTopBar(
    session: ComputerSession,
    chat: OpenChat,
    actions: ChatActions,
    sidebar: Sidebar?,
    readShortcut: @Composable () -> Unit,
) {
    val navigator = LocalNavigator.current
    val summary = chat.summary
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (sidebar == null) {
            IconAction(Icons.Back, "Back", session::closeChat)
        } else {
            IconAction(Icons.Sidebar, if (sidebar.visible) "Hide sidebar" else "Show sidebar", sidebar::toggle)
        }
        Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
            Text(
                summary?.title?.ifEmpty { null } ?: "Chat", Modifier.semantics { heading() },
                style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            val sub = listOfNotNull(summary?.providerLabel?.ifEmpty { null }, summary?.selectedModel).joinToString(" · ")
            if (sub.isNotEmpty()) Muted(sub, maxLines = 1)
        }
        readShortcut()
        if (summary == null || summary.archived) return@Row
        LiveButton(session, chat)
        if (chat.detail != null) IconAction(Icons.Sliders, "Model and options", { navigator.open(Overlay.Options(chat)) })
        MarkButton(chat, summary, actions)
        MoreButton(
            listOfNotNull(
                renameEntry(session, navigator, summary),
                ChatMenuEntry("Archive", Icons.Archive) { navigator.open(confirmArchive(ARCHIVE_TEXT) { actions.archive(summary) }) },
            ),
        )
    }
}

/** Goes on with the chat by voice, or returns to the call with it. */
@Composable
private fun LiveButton(session: ComputerSession, chat: OpenChat) {
    val app = LocalApp.current
    val computer = app.selected ?: return
    val me = session.me ?: return
    if (!me.chatLive && !me.live) return
    val isInCall = app.calls.isIn(computer, chat.ref)
    IconAction(
        Icons.Live, if (isInCall) "Return to the call" else "Live",
        { if (me.chatLive) app.calls.open(computer, session, chat.ref) else app.toasts.error(OLD_LIVE) },
        tint = if (isInCall) Creso.colors.accent else Creso.colors.text,
    )
}

private const val OLD_LIVE = "Update CresoEdit on the computer to use Live in a chat."

/** What is needed rarely. */
@Composable
private fun MoreButton(entries: List<ChatMenuEntry>) {
    var open by remember { mutableStateOf(false) }
    Box {
        IconAction(Icons.More, "More actions", { open = true })
        ChatMenu(open, entries) { open = false }
    }
}

private const val ARCHIVE_TEXT =
    "The conversation moves to the project's archive. You can read or restore it anytime."

@Composable
private fun MarkButton(chat: OpenChat, summary: ChatSummary, actions: ChatActions) {
    val marked = summary.marked ?: return
    IconAction(
        if (marked) Icons.BookmarkFilled else Icons.Bookmark,
        if (marked) "Remove mark" else "Mark chat",
        { actions.setMarked(chat.ref, !marked) },
        tint = if (marked) Creso.colors.accent else Creso.colors.text,
    )
}

/** The state of the chat, and at its right edge the button that reads a reply. */
@Composable
private fun InfoBar(session: ComputerSession, chat: OpenChat, detail: ChatDetail, list: LazyListState) {
    // As high as the button also without it, so that the messages do not move when it comes or goes.
    val height = if (session.me?.readAloud == true) READ_SHORTCUT_SIZE else 36.dp
    Row(Modifier.fillMaxWidth().heightIn(min = height), verticalAlignment = Alignment.CenterVertically) {
        ChatInfo(chat, detail.head, Modifier.weight(1f))
        // What is drawn ends where the messages do.
        val end = LocalChatInset.current - (READ_SHORTCUT_SIZE - READ_CIRCLE_SIZE) / 2
        ReadShortcut(session, chat, detail.messages, list, Modifier.padding(end = end))
    }
}

/** Status, usage limit, provider, and account; scrolls sideways when the screen is narrow. */
@Composable
private fun ChatInfo(chat: OpenChat, head: ChatHead, modifier: Modifier) {
    val navigator = LocalNavigator.current
    Row(
        modifier.horizontalScroll(rememberScrollState()).padding(horizontal = LocalChatInset.current),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        if (!head.summary.archived) {
            StatusPill(chatStatus(head.summary, head.needsApproval))
            UsageLine(head)
        }
        val options = ChatSwitch.options(head)
        if (options == null) {
            Muted(ChatSwitch.accountLabel(head).takeIf { head.summary.profileLabel.isNotEmpty() }.orEmpty())
            return@Row
        }
        if (options.providers.isNotEmpty()) {
            MenuChip(head.summary.providerLabel.ifEmpty { "Provider" }, "Switch provider", options.canSwitch) {
                navigator.open(Overlay.Provider(chat))
            }
        }
        if (ChatSwitch.hasAccountChoice(options)) {
            MenuChip(ChatSwitch.accountLabel(head), "Switch account", options.canSwitch) {
                navigator.open(Overlay.Account(chat))
            }
        } else if (head.summary.profileLabel.isNotEmpty()) {
            Muted(ChatSwitch.accountLabel(head))
        }
    }
}

@Composable
private fun MenuChip(label: String, action: String, enabled: Boolean, onClick: () -> Unit) {
    val color = if (enabled) Creso.colors.text else Creso.colors.muted
    Row(
        Modifier.heightIn(min = 40.dp).clip(RoundedCornerShape(10.dp))
            .clickable(enabled, onClickLabel = action, role = Role.Button, onClick = onClick).padding(horizontal = 6.dp),
        Arrangement.spacedBy(4.dp),
        Alignment.CenterVertically,
    ) {
        Text(label, color = color, style = MaterialTheme.typography.bodySmall)
        Icon(Icons.Down, null, Modifier.size(14.dp), Creso.colors.muted)
    }
}

/** The usage limit that matters most, with its reset time. */
@Composable
private fun UsageLine(head: ChatHead) {
    if (head.usageLimits.isEmpty()) return
    val navigator = LocalNavigator.current
    val now by rememberNow()
    val limit = Usage.headline(head.usageLimits.map { Usage.current(it, now) }) ?: return
    Row(
        Modifier.heightIn(min = 40.dp).clip(RoundedCornerShape(10.dp))
            .clickable(onClickLabel = "Usage limits", role = Role.Button) { navigator.open(Overlay.Usage) }.padding(horizontal = 6.dp),
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
    ) {
        Dot(usageColor(Usage.level(limit.usedPercent)), size = 7)
        Muted("${limit.shortLabel.ifEmpty { limit.label }} ${Usage.percent(limit)}%")
    }
}

@Composable
fun usageColor(level: UsageLevel) = when (level) {
    UsageLevel.Ok -> Creso.colors.ok
    UsageLevel.Warn -> Creso.colors.warn
    UsageLevel.Danger -> Creso.colors.danger
}

/** The current time in seconds, updated twice a minute while the app is on screen. */
@Composable
fun rememberNow(): LongState {
    val app = LocalApp.current
    val now = remember { mutableLongStateOf(app.times.nowSecs()) }
    LaunchedEffect(app, app.isForeground) {
        while (app.isForeground) {
            now.longValue = app.times.nowSecs()
            delay(CLOCK_STEP)
        }
    }
    return now
}

private const val CLOCK_STEP = 30_000L
