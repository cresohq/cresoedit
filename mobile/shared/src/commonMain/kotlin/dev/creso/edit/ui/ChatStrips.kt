package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.AgentPlan
import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.PermissionOption
import dev.creso.edit.api.PermissionRequest
import dev.creso.edit.api.QueuedPrompt
import dev.creso.edit.api.RunState
import dev.creso.edit.api.ScheduledPrompt
import dev.creso.edit.logic.backgroundHeader
import dev.creso.edit.logic.wakeupLabel
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.PromptAction
import kotlinx.coroutines.launch

/**
 * Everything between the messages and the message field: approvals, a usage limit, background
 * work, planned and queued messages. It scrolls by itself, so the messages keep their place.
 */
@Composable
fun ChatStrips(session: ComputerSession, chat: OpenChat, head: ChatHead, actions: ChatActions, follow: FollowState) {
    val active = !head.summary.archived
    Column(
        Modifier.fillMaxWidth().heightIn(max = 300.dp).verticalScroll(rememberScrollState()).padding(horizontal = LocalChatInset.current),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        head.pendingPermission?.let { PermissionStrip(session, chat, it, actions) }
        head.pendingPlan?.let { PlanStrip(session, chat, it) }
        chat.setup?.let { SetupStrip(session, chat, it, actions) }
        if (active) {
            head.summary.usageLimitContinueAtSecs?.let { UsageLimitStrip(chat, it, head.summary.lastError, actions) }
            BackgroundStrip(chat, head, actions)
        }
        if (head.scheduledItems.isNotEmpty()) ScheduledStrip(chat, head.scheduledItems, actions)
        QueueStrip(session, chat, head, actions, follow)
    }
}

@Composable
internal fun Strip(color: Color, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(color.soft()).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        content = content,
    )
}

@Composable
private fun StripTitle(text: String) = Text(text, fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.bodyMedium)

// Approvals

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PermissionStrip(session: ComputerSession, chat: OpenChat, request: PermissionRequest, actions: ChatActions) {
    val scope = rememberCoroutineScope()
    var busy by remember(request.requestId) { mutableStateOf(false) }
    Strip(Creso.colors.warn) {
        Text(
            "Approval needed: ${request.title}", Modifier.semantics { liveRegion = LiveRegionMode.Assertive },
            fontWeight = FontWeight.SemiBold,
        )
        if (request.description.isNotEmpty()) {
            SelectionContainer {
                Text(request.description, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
            }
        }
        if (!session.allowsApprovals) {
            Muted(APPROVALS_OFF)
            return@Strip
        }
        fun answer(option: PermissionOption) {
            busy = true
            scope.launch {
                if (!actions.answerPermission(chat.ref, request.requestId, option.optionId)) busy = false
            }
        }
        // Some agents ask for the approval of a plan like for a permission.
        val rejection = request.options.find { !it.allows }.takeIf { chat.takesReason(request.requestId) }
        val draft = chat.composer.rejection?.takeIf { it.requestId == request.requestId }
        if (rejection != null && draft != null) {
            RejectionReason(chat, draft, actions, busy, onAnswered = {}) { answer(rejection) }
            return@Strip
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (option in request.options) {
                val color = if (option.allows) Creso.colors.ok else Creso.colors.danger
                FilledAction(
                    option.label, { if (option == rejection) chat.composer.startRejection(request.requestId) else answer(option) },
                    enabled = !busy && chat.composer.rejection?.sending != true, color = color,
                )
            }
        }
    }
}

@Composable
private fun PlanStrip(session: ComputerSession, chat: OpenChat, plan: AgentPlan) {
    val navigator = LocalNavigator.current
    Strip(Creso.colors.warn) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(
                "Plan approval: ${plan.name ?: "Review the plan"}",
                Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Assertive }, fontWeight = FontWeight.SemiBold,
            )
            QuietAction("Open Plan", { navigator.open(Overlay.Plan(plan, chat)) })
        }
        plan.overview?.ifBlank { null }?.let { Muted(it, maxLines = 3) }
        PlanAnswer(session, chat, plan) {}
    }
}

// Waiting and background work

@Composable
private fun UsageLimitStrip(chat: OpenChat, continueAt: Long, error: String?, actions: ChatActions) {
    val times = LocalApp.current.times
    Strip(Creso.colors.warn) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                StripTitle("Usage limit reached")
                Muted("Will send continue after ${times.day(continueAt)}.")
            }
            QuietAction(
                if (chat.cancellingUsageLimit) "Cancelling…" else "Cancel", { actions.cancelUsageLimitContinue(chat) },
                enabled = !chat.cancellingUsageLimit, description = "Cancel continuing after the usage limit resets",
            )
        }
        if (!error.isNullOrEmpty()) Muted(error, maxLines = 4)
    }
}

@Composable
private fun BackgroundStrip(chat: OpenChat, head: ChatHead, actions: ChatActions) {
    val wakeup = head.summary.backgroundWakeup
    val tasks = head.backgroundTasks
    if (tasks.isEmpty() && wakeup == null) return
    val times = LocalApp.current.times
    Strip(Creso.colors.accent) {
        StripTitle(backgroundHeader(tasks.size))
        if (wakeup != null) {
            val stopping = chat.cancellingWakeupAt == wakeup.atSecs
            StopRow(Icons.Clock, wakeupLabel(wakeup, times), stopping, "Cancel wake-up") { actions.cancelWakeup(chat, wakeup.atSecs) }
        }
        for (task in tasks) {
            val label = listOf(task.label, task.name, task.description, "Background task").first { it.isNotEmpty() }
            val stop = { actions.stopTask(chat, task.id) }
            StopRow(Icons.Terminal, label, task.id in chat.stoppingTasks, "Stop $label", stop.takeIf { task.canStop })
        }
    }
}

@Composable
private fun StopRow(
    icon: ImageVector,
    label: String,
    stopping: Boolean,
    description: String,
    onStop: (() -> Unit)?,
) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(icon, null, Modifier.size(16.dp), Creso.colors.muted)
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (onStop != null) {
            QuietAction(if (stopping) "Stopping…" else "Stop", onStop, enabled = !stopping, description = description)
        }
    }
}

// Planned and queued messages

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ScheduledStrip(chat: OpenChat, items: List<ScheduledPrompt>, actions: ChatActions) {
    val times = LocalApp.current.times
    val busy = chat.scheduledActions.isNotEmpty()
    Strip(Creso.colors.muted) {
        StripTitle("Scheduled (${items.size})")
        for (item in items) {
            val running = chat.scheduledActions[item.id]
            PromptPreview("Send at ${times.day(item.sendAtSecs)} · ${preview(item.text, item.attachmentCount)}")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                QuietAction(if (running == PromptAction.Send) "Sending…" else "Send Now", { actions.sendScheduled(chat, item.id) }, enabled = !busy)
                QuietAction(if (running == PromptAction.Remove) "Removing…" else "Remove", { actions.removeScheduled(chat, item.id) }, enabled = !busy)
            }
        }
    }
}

@Composable
private fun PromptPreview(text: String) =
    Text(text, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)

private fun preview(text: String, attachments: Int): String = when {
    text.isNotEmpty() -> text
    attachments > 0 -> attachmentsLabel(attachments)
    else -> "Message"
}

@Composable
private fun QueueStrip(session: ComputerSession, chat: OpenChat, head: ChatHead, actions: ChatActions, follow: FollowState) {
    // The message that starts the agent is shown among the messages.
    val items = head.queueItems.filter { it.id != head.connectingPromptId }
    if (items.isEmpty()) return
    val sending = head.queueItems.any { it.sending } || chat.queueActions.values.any { it != PromptAction.Remove }
    val planBlocks = head.pendingPlan != null && !session.allowsApprovals
    Strip(Creso.colors.muted) {
        StripTitle("Queued (${items.size})")
        for (item in items) QueuedItem(chat, item, head, actions, canSend = !sending && !planBlocks, follow)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun QueuedItem(chat: OpenChat, item: QueuedPrompt, head: ChatHead, actions: ChatActions, canSend: Boolean, follow: FollowState) {
    val navigator = LocalNavigator.current
    val running = chat.queueActions[item.id]
    val busy = item.sending || running != null
    val send = when {
        head.summary.runState == RunState.Connecting -> "Send Next"
        head.summary.runState.isBusy -> "Stop & Send"
        else -> "Send Now"
    }
    PromptPreview(preview(item.text, item.attachmentCount))
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        QuietAction("Edit", { navigator.open(Overlay.EditQueued(chat, item)) }, enabled = !busy)
        if (head.offersSteering) {
            QuietAction(
                if (running == PromptAction.Steer) "Steering…" else "Steer",
                {
                    // The steered message and its reply land at the end.
                    follow.following = true
                    actions.steer(chat, item.id)
                },
                enabled = head.canSteer && canSend && !busy, description = "Steer: send into the running turn",
            )
        }
        QuietAction(
            if (item.sending || running == PromptAction.Send) "Sending…" else send,
            { actions.sendQueued(chat, item.id) }, enabled = canSend && !busy,
        )
        QuietAction(if (running == PromptAction.Remove) "Removing…" else "Remove", { actions.removeQueued(chat, item.id) }, enabled = !busy)
    }
}
