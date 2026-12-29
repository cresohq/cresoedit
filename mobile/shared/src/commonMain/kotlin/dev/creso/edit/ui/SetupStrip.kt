package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.SetupChange
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.SetupChoice

/** Setup changes an agent proposes: the same as in the dialog on the computer. */
@Composable
internal fun SetupStrip(session: ComputerSession, chat: OpenChat, choice: SetupChoice, actions: ChatActions) {
    val canAnswer = session.allowsApprovals
    Strip(Creso.colors.warn) {
        Text(
            "The agent wants to change CresoEdit", Modifier.semantics { liveRegion = LiveRegionMode.Assertive },
            fontWeight = FontWeight.SemiBold,
        )
        choice.proposal.reason?.ifBlank { null }?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
        choice.proposal.changes.forEachIndexed { index, change ->
            Change(change, index in choice.checked, canAnswer && !choice.sending && choice.canCheck(index)) { choice.toggle(index) }
        }
        if (!canAnswer) {
            Muted("The proposal waits for your answer on the computer. $APPROVALS_OFF")
            return@Strip
        }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
            FilledAction(
                "Apply (${choice.count})", { actions.answerSetup(chat, accepted = true) }, Modifier.weight(1f),
                !choice.sending && choice.count > 0, Creso.colors.ok,
            )
            FilledAction(
                "Reject", { actions.answerSetup(chat, accepted = false) }, Modifier.weight(1f),
                !choice.sending, Creso.colors.danger,
            )
        }
    }
}

@Composable
private fun Change(change: SetupChange, checked: Boolean, enabled: Boolean, onToggle: () -> Unit) {
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(checked, enabled, Role.Checkbox) { onToggle() },
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            Checkbox(checked, onCheckedChange = null, enabled = enabled)
            Text("${change.area} · ${change.title}", Modifier.weight(1f), fontWeight = FontWeight.Medium)
        }
        change.old?.let { Value("Now", it) }
        Value(if (change.old == null) "Adds" else "New", change.new)
        change.note?.let { Text(it, color = Creso.colors.warn, style = MaterialTheme.typography.bodySmall) }
        if (change.onComputer) Muted("Can only be confirmed on the computer. An answer here leaves it out.")
    }
}

@Composable
private fun Value(label: String, text: String) {
    Muted(label)
    Text(
        text,
        Modifier.fillMaxWidth().clip(RoundedCornerShape(6.dp)).background(Creso.colors.surface)
            .padding(horizontal = 8.dp, vertical = 4.dp),
        fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall,
    )
}
