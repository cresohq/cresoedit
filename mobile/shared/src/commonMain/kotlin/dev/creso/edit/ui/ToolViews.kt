package dev.creso.edit.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.ToolCall
import dev.creso.edit.api.ToolStatus
import dev.creso.edit.logic.GroupedCalls
import dev.creso.edit.logic.SubagentBlock

/** Tool calls of a message: more than two fold into one line, subagents get their own card. */
@Composable
fun ToolCalls(message: Long, grouped: GroupedCalls, unfolding: Unfolding) {
    if (grouped.calls.size > 2) {
        CallGroup(message, grouped.calls, unfolding)
    } else {
        for (call in grouped.calls) CallView(message, call, unfolding)
    }
    for (block in grouped.subagents) SubagentCard(message, block, unfolding)
}

@Composable
private fun CallGroup(message: Long, calls: List<ToolCall>, unfolding: Unfolding) {
    val running = calls.count { it.status == ToolStatus.Running || it.status == ToolStatus.Pending }
    val failed = calls.count { it.status == ToolStatus.Failed }
    val state = when {
        running > 0 -> "$running running"
        failed > 0 -> "$failed failed"
        else -> "all done"
    }
    Foldable("$message:toolgroup", unfolding, {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("🛠 ${calls.size} tool calls ($state)", style = MaterialTheme.typography.bodyMedium)
            Muted(calls.last().name, Modifier.weight(1f), maxLines = 1)
        }
    }) { for (call in calls) CallView(message, call, unfolding) }
}

@Composable
private fun CallView(message: Long, call: ToolCall, unfolding: Unfolding) {
    Foldable("$message:tool:${call.callId.ifEmpty { call.name }}", unfolding, {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            StatusMark(call.status)
            Text(call.name.ifEmpty { "tool" }, fontWeight = FontWeight.Medium, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
            Muted(call.summary, Modifier.weight(1f), maxLines = 1)
        }
    }) {
        if (call.touchedFiles.isNotEmpty()) Muted("Files: ${call.touchedFiles.joinToString(", ")}")
        Output(call.output?.ifEmpty { null } ?: call.summary.ifEmpty { "(no output)" })
    }
}

/** Long outputs are cut: a phone cannot lay out megabytes of text at once. */
@Composable
private fun Output(text: String) {
    val shown = if (text.length > MAX_OUTPUT) text.take(MAX_OUTPUT) + "\n… (${text.length - MAX_OUTPUT} more characters)" else text
    Text(shown, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall)
}

private const val MAX_OUTPUT = 20_000

@Composable
private fun StatusMark(status: ToolStatus) {
    val (mark, color) = statusLook(status)
    Text(mark, Modifier.semantics { contentDescription = statusName(status) }, color)
}

@Composable
private fun statusLook(status: ToolStatus): Pair<String, Color> = when (status) {
    ToolStatus.Completed -> "✓" to Creso.colors.ok
    ToolStatus.Failed -> "✕" to Creso.colors.danger
    ToolStatus.Running -> "⟳" to Creso.colors.accent
    else -> "…" to Creso.colors.muted
}

private fun statusName(status: ToolStatus): String = when (status) {
    ToolStatus.Completed -> "Done"
    ToolStatus.Pending -> "Queued"
    else -> status.name
}

@Composable
private fun SubagentCard(message: Long, block: SubagentBlock, unfolding: Unfolding) {
    val launch = block.launch
    val status = block.status
    Foldable("$message:subagent:${launch.callId}", unfolding, {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "🤖 ${block.title}", Modifier.weight(1f), Creso.colors.subagent,
                    fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Badge(statusName(status), statusLook(status).second)
            }
            if (block.detail.isNotEmpty()) Muted(block.detail, maxLines = 2)
            if (block.activity.isNotEmpty()) Muted(block.activity, maxLines = 1)
        }
    }) {
        launch.subagent?.prompt?.ifEmpty { null }?.let { Section("Prompt", it) }
        for (call in block.children) CallView(message, call, unfolding)
        (launch.subagent?.answer?.ifEmpty { null } ?: launch.output?.ifEmpty { null })?.let { Section("Answer", it) }
    }
}

@Composable
private fun Section(title: String, text: String) {
    Heading(title)
    Output(text)
}
