package dev.creso.edit.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.Routine
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.RoutineAction
import dev.creso.edit.logic.Times
import dev.creso.edit.logic.isRunning
import dev.creso.edit.logic.lastRunText
import dev.creso.edit.logic.nextRunText
import dev.creso.edit.logic.routineActions
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.ROUTINES_NEED_APPROVALS
import dev.creso.edit.session.RoutineActions

/** The routines of a project. Older computers only list them. */
@Composable
fun RoutinesTab(session: ComputerSession, workspace: String, routines: List<Routine>?) {
    if (routines == null) return EmptyState("Routines are loading for this project…")
    val me = session.me
    val manages = me?.manageRoutines == true
    val canStart = manages && session.allowsApprovals
    val actions = remember(session) { RoutineActions(session) }
    val phoneTimes = LocalApp.current.times
    val times = remember(phoneTimes, me) { phoneTimes.inZone(me?.timeZone, me?.utcOffsetSecs) }
    val otherZone = remember(phoneTimes, me) { phoneTimes.otherZone(me?.timeZone, me?.utcOffsetSecs) }
    TabList {
        item("header") {
            RoutinesHeader(otherZone, onNew = { actions.open(workspace, null) }.takeIf { canStart })
        }
        when {
            !manages -> note("hint", "To create and change routines from here, update CresoEdit on the computer.")
            !canStart -> item("hint") { Banner(ROUTINES_NEED_APPROVALS, color = Creso.colors.warn) }
        }
        if (routines.isEmpty()) {
            item("empty") {
                EmptyState(
                    "No routines yet. A routine runs a prompt again and again at set times, for example “triage new " +
                        "issues” every morning.",
                )
            }
        }
        items(routines, key = { it.id }) { routine ->
            RoutineCard(session, workspace, routine, times, if (manages) routineActions(routine, canStart) else emptyList(), actions)
        }
    }
}

@Composable
private fun RoutinesHeader(otherZone: String?, onNew: (() -> Unit)?) = Card {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Column(Modifier.weight(1f)) {
            Text("Routines", fontWeight = FontWeight.SemiBold)
            Muted("Prompts an agent runs on a schedule, each time in a new chat.")
            if (otherZone != null) Muted("Times are those of the computer ($otherZone).")
        }
        if (onNew != null) FilledAction("New Routine", onNew)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RoutineCard(
    session: ComputerSession,
    workspace: String,
    routine: Routine,
    times: Times,
    offered: List<RoutineAction>,
    actions: RoutineActions,
) {
    val navigator = LocalNavigator.current
    val last = routine.lastRun
    fun press(action: RoutineAction) {
        if (action != RoutineAction.Delete) return actions.act(workspace, routine.id, action)
        val stops = if (routine.isRunning) " The run in progress is stopped." else ""
        navigator.open(
            Overlay.Confirm("Delete this routine?", "“${routine.name}” is deleted. Its chats stay.$stops", "Delete", true) {
                actions.act(workspace, routine.id, action)
            },
        )
    }
    Card {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                routine.name, Modifier.weight(1f),
                color = if (routine.paused) Creso.colors.muted else Creso.colors.text, fontWeight = FontWeight.SemiBold,
            )
            if (routine.paused) Badge("Paused", Creso.colors.muted)
            if (last != null && (!routine.paused || routine.isRunning)) Badge(last.label, runColor(last.result))
        }
        Muted(routine.schedule)
        Muted(nextRunText(routine, times))
        if (last != null) Muted("Last run: ${lastRunText(last, times)}")
        val chat = last?.chatId ?: routine.chatIds.firstOrNull()
        if (chat != null || offered.isNotEmpty()) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (chat != null) QuietAction("Open Last Chat", { session.openChat(ChatRef(workspace, chat)) })
                for (action in offered) {
                    QuietAction(action.label, { press(action) }, description = "${action.label}: ${routine.name}")
                }
            }
        }
    }
}

@Composable
private fun runColor(result: String): Color = when (result) {
    "running", "done" -> Creso.colors.accent
    "failed" -> Creso.colors.danger
    "skipped" -> Creso.colors.warn
    else -> Creso.colors.muted
}
