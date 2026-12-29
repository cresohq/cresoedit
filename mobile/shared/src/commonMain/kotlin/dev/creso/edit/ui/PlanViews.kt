package dev.creso.edit.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.AgentPlan
import dev.creso.edit.api.PlanDecision
import dev.creso.edit.api.PlanTodo
import dev.creso.edit.api.TodoStatus
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.RejectionDraft
import kotlinx.coroutines.launch

/** A plan inside a message. [chat] is set while the plan can be answered from here. */
@Composable
fun PlanCard(plan: AgentPlan, chat: OpenChat?) {
    val navigator = LocalNavigator.current
    Card {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(plan.name ?: "Plan", Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
            DecisionBadge(plan.decision)
        }
        plan.overview?.ifBlank { null }?.let { Muted(it) }
        val todos = plan.todos + plan.phases.flatMap { it.todos }
        for (todo in todos.take(PREVIEW)) TodoRow(todo)
        if (todos.size > PREVIEW) Muted("+ ${todos.size - PREVIEW} more steps")
        if (plan.hasDetails) {
            QuietAction("Open Plan", {
                navigator.open(Overlay.Plan(plan, chat.takeIf { plan.decision == PlanDecision.Pending }))
            })
        }
    }
}

private const val PREVIEW = 6

@Composable
private fun DecisionBadge(decision: PlanDecision) = when (decision) {
    PlanDecision.Informational -> Unit
    PlanDecision.Pending -> Badge("Pending", Creso.colors.warn)
    PlanDecision.Accepted -> Badge("Approved", Creso.colors.ok)
    PlanDecision.Rejected -> Badge("Rejected", Creso.colors.danger)
    PlanDecision.Cancelled -> Badge("Cancelled", Creso.colors.muted)
}

@Composable
private fun TodoRow(todo: PlanTodo) {
    val (mark, state) = when (todo.status) {
        TodoStatus.Completed -> "☑" to "Done"
        TodoStatus.InProgress -> "◐" to "In progress"
        TodoStatus.Cancelled -> "⊘" to "Cancelled"
        TodoStatus.Pending -> "☐" to "Open"
    }
    Row(
        Modifier.clearAndSetSemantics { contentDescription = "$state: ${todo.content}" },
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(mark, color = if (todo.status == TodoStatus.Completed) Creso.colors.ok else Creso.colors.muted)
        Text(todo.content, color = if (todo.status == TodoStatus.Cancelled) Creso.colors.muted else Creso.colors.text)
    }
}

/** A plan with all its steps, and the answer buttons while it waits. */
@Composable
fun PlanSheet(session: ComputerSession, overlay: Overlay.Plan, onClose: () -> Unit) {
    val plan = overlay.plan
    val subtitle = plan.decision.takeIf { it != PlanDecision.Informational }?.let { "Status: ${it.name.lowercase()}" }
    Sheet(plan.name ?: "Plan", onClose, subtitle, footer = { overlay.chat?.let { PlanAnswer(session, it, plan, onClose) } }) {
        plan.overview?.ifBlank { null }?.let { Text(it, color = Creso.colors.muted) }
        if (plan.planMarkdown.isNotBlank()) MarkdownView(plan.planMarkdown)
        if (plan.phases.isNotEmpty()) {
            for (phase in plan.phases) {
                Card {
                    Text(phase.name, fontWeight = FontWeight.SemiBold)
                    for (todo in phase.todos) TodoRow(todo)
                }
            }
        } else if (plan.todos.isNotEmpty()) {
            Card {
                Text("Checklist", fontWeight = FontWeight.SemiBold)
                for (todo in plan.todos) TodoRow(todo)
            }
        }
        if (!plan.hasDetails) EmptyState("This plan has no content.")
    }
}

const val APPROVALS_OFF = "Remote approvals are turned off in CresoEdit under Settings → Remote."

/** Approve and Reject, or why they are missing. */
@Composable
fun PlanAnswer(session: ComputerSession, chat: OpenChat, plan: AgentPlan, onAnswered: () -> Unit) {
    if (!session.allowsApprovals) {
        Muted(APPROVALS_OFF)
        return
    }
    val scope = rememberCoroutineScope()
    val actions = remember(session) { ChatActions(session) }
    val draft = chat.composer.rejection?.takeIf { it.requestId == plan.requestId }
    var busy by remember(plan.requestId) { mutableStateOf(false) }
    fun answer(accepted: Boolean) {
        busy = true
        scope.launch {
            if (actions.answerPlan(chat.ref, plan.requestId, accepted)) onAnswered() else busy = false
        }
    }
    if (draft != null) {
        RejectionReason(chat, draft, actions, busy, onAnswered) { answer(false) }
        return
    }
    Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.spacedBy(8.dp)) {
        FilledAction("Approve Plan", { answer(true) }, Modifier.weight(1f), !busy, Creso.colors.ok)
        FilledAction(
            "Reject",
            { if (chat.takesReason(plan.requestId)) chat.composer.startRejection(plan.requestId) else answer(false) },
            Modifier.weight(1f), !busy && chat.composer.rejection?.sending != true, Creso.colors.danger,
        )
    }
}

/** Whether the computer takes a reason when the plan or permission [request] is rejected. */
internal fun OpenChat.takesReason(request: String): Boolean = detail?.head?.rejectionReasonFor == request

/**
 * Asks why a plan is rejected. **Reject** stays where it was and works without a reason, so a
 * second tap is enough. The field does not take the focus: the keyboard would move the button.
 */
@Composable
internal fun RejectionReason(
    chat: OpenChat,
    draft: RejectionDraft,
    actions: ChatActions,
    busy: Boolean,
    onAnswered: () -> Unit,
    onRejectOnly: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val waiting = busy || draft.sending
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        OutlinedTextField(
            draft.text, { draft.text = it }, Modifier.fillMaxWidth(), readOnly = waiting, maxLines = 5,
            label = { Text("What should be different? (optional)") },
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        )
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            QuietAction("Cancel", chat.composer::cancelRejection, Modifier.weight(1f), enabled = !waiting)
            FilledAction(
                if (waiting) "Rejecting…" else "Reject",
                {
                    if (draft.reason.isEmpty()) {
                        onRejectOnly()
                    } else {
                        scope.launch { if (actions.rejectPlan(chat, draft)) onAnswered() }
                    }
                },
                Modifier.weight(1f), !waiting, Creso.colors.danger,
            )
        }
    }
}
