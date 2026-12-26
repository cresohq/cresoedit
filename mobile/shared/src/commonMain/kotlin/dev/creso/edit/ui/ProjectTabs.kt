package dev.creso.edit.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.GitFile
import dev.creso.edit.api.GitOverview
import dev.creso.edit.api.ManualTest
import dev.creso.edit.api.PilotResult
import dev.creso.edit.api.PilotRun
import dev.creso.edit.api.PilotState
import dev.creso.edit.api.PilotStatus
import dev.creso.edit.api.Routine
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.lastRunText
import dev.creso.edit.logic.nextRunText
import dev.creso.edit.session.ComputerSession

@Composable
private fun TabList(content: LazyListScope.() -> Unit) = LazyColumn(
    Modifier.fillMaxSize(),
    contentPadding = ListPadding,
    verticalArrangement = Arrangement.spacedBy(8.dp),
    content = content,
)

private fun LazyListScope.section(title: String) =
    item("title:$title") { Heading(title, Modifier.padding(start = 4.dp, top = 8.dp)) }

// Git

@Composable
fun GitTab(session: ComputerSession, git: GitOverview?) {
    if (git == null) return EmptyState("Loading Git status…")
    if (!git.isRepo) return EmptyState("This project is not a Git repository.")
    val groups = listOf(
        "Conflicted" to git.conflicted,
        "Staged Changes" to git.staged,
        "Modified (Unstaged)" to git.unstaged,
        "Untracked" to git.untracked,
    ).filter { it.second.isNotEmpty() }
    TabList {
        item("branch") { GitHeader(session, git) }
        if (groups.isEmpty()) item("clean") { EmptyState("Working tree clean. No uncommitted files.") }
        for ((title, files) in groups) {
            section("$title (${files.size})")
            items(files) { GitRow(it) }
        }
    }
}

@Composable
private fun GitHeader(session: ComputerSession, git: GitOverview) {
    val state = listOfNotNull(
        git.upstream,
        "↑${git.ahead}".takeIf { git.ahead > 0 },
        "↓${git.behind}".takeIf { git.behind > 0 },
        "MERGING".takeIf { git.inMerge },
        "REBASING".takeIf { git.inRebase },
    )
    Card {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.weight(1f)) {
                Text(if (git.detached) "Detached (${git.branch})" else git.branch, fontWeight = FontWeight.SemiBold)
                Muted(state.joinToString(" · ").ifEmpty { "Up to date" })
            }
            QuietAction(if (session.gitRefreshing) "Refreshing…" else "Refresh", session::refreshGit, enabled = !session.gitRefreshing)
        }
    }
}

@Composable
private fun GitRow(file: GitFile) {
    val color = when (file.badge) {
        "A", "?" -> Creso.colors.ok
        "D", "!" -> Creso.colors.danger
        "M", "R" -> Creso.colors.warn
        else -> Creso.colors.muted
    }
    val from = file.originalPath?.let { "from $it" } ?: file.path.substringBeforeLast('/', "")
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Badge(file.badge, color, Modifier.widthIn(min = 24.dp))
        Column {
            Text(file.path.substringAfterLast('/'), style = MaterialTheme.typography.bodyMedium)
            if (from.isNotEmpty()) Muted(from)
        }
    }
}

// Creso Pilot

@Composable
fun PilotTab(session: ComputerSession, workspace: String, pilot: PilotStatus?) {
    if (pilot == null) return EmptyState("Creso Pilot is loading for this project…")
    val runs = pilot.allRuns
    TabList {
        item("state") { PilotHeader(session, workspace, pilot) }
        section(if (runs.size > 1) "Now (${runs.size})" else "Now")
        if (runs.isEmpty()) note("no-run", "No issue in progress.")
        items(runs) { RunCard(session, workspace, it, runs.size) }
        section("Queue (${pilot.queue.size})")
        item("queue-tools") { QueueTools(session, workspace, pilot) }
        if (pilot.queue.isEmpty()) {
            val loaded = pilot.queueLoadedAt != null || pilot.queueLoading
            note("no-queue", if (loaded) "The queue is empty." else "The queue has not been loaded yet.")
        }
        items(pilot.queue) { item ->
            Column(Modifier.padding(horizontal = 4.dp)) {
                Text("#${item.number} ${item.title}", color = if (item.needs == null) Creso.colors.text else Creso.colors.muted)
                val waits = item.waitingOn.takeIf { it.isNotEmpty() }?.joinToString(", ") { "#$it" }?.let { "waits for $it" }
                (item.needs ?: waits)?.let { Muted(it) }
            }
        }
        section("Results")
        if (pilot.results.isEmpty()) note("no-result", "No issues finished yet.")
        items(pilot.results) { ResultRow(it) }
        section("Manual tests (${pilot.openTests} open)")
        if (pilot.manualTests.isEmpty()) note("no-test", "Nothing to test yet.")
        items(pilot.manualTests) { TestCard(it) }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PilotHeader(session: ComputerSession, workspace: String, pilot: PilotStatus) {
    val navigator = LocalNavigator.current
    val times = LocalApp.current.times
    val waiting = pilot.state == PilotState.Waiting
    val running = waiting || pilot.state == PilotState.Running
    Card {
        Text("Creso Pilot", fontWeight = FontWeight.SemiBold)
        val retry = pilot.retryAt?.takeIf { waiting }?.let { " · retry at ${times.clock(it)}" }.orEmpty()
        Muted(pilot.stateLabel.ifEmpty { pilot.state.name } + retry)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val start = when (pilot.state) {
                PilotState.Waiting -> "Retry Now"
                PilotState.Paused -> "Resume"
                else -> "Start"
            }
            FilledAction(start, { session.controlPilot(workspace, "play") }, enabled = pilot.canStart || waiting)
            QuietAction("Pause", { session.controlPilot(workspace, "pause") }, enabled = running)
            QuietAction("Stop", {
                navigator.open(
                    Overlay.Confirm("Stop Creso Pilot?", "Every running issue goes back to the queue.", "Stop", true) {
                        session.controlPilot(workspace, "stop")
                    },
                )
            }, enabled = pilot.state != PilotState.Idle)
        }
        if (!pilot.canStart) pilot.startBlocker?.let { Muted(it) }
        pilot.error?.let { Banner(it) }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RunCard(session: ComputerSession, workspace: String, run: PilotRun, runs: Int) {
    val navigator = LocalNavigator.current
    val times = LocalApp.current.times
    val open = rememberLinkOpener()
    Card {
        Text("#${run.number} ${run.title}", fontWeight = FontWeight.SemiBold)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Chip(run.phase)
            if (runs > 1 && run.slot > 0) Chip("Slot ${run.slot}")
            run.provider?.let { Chip(it) }
            run.retryAt?.let { Muted("retry at ${times.clock(it)}") }
            Muted(times.elapsed(run.startedAt))
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (run.url.isNotEmpty()) QuietAction("Issue on GitHub", { open(run.url) })
            run.chatId?.let { chat -> QuietAction("Open Chat", { session.openChat(ChatRef(workspace, chat)) }) }
            if (run.step != "stopping") {
                QuietAction("Stop", {
                    navigator.open(
                        Overlay.Confirm("Stop #${run.number}?", "It goes back to the queue; other issues keep running.", "Stop", true) {
                            session.stopPilotIssue(workspace, run.number)
                        },
                    )
                })
            }
        }
    }
}

@Composable
private fun QueueTools(session: ComputerSession, workspace: String, pilot: PilotStatus) {
    val times = LocalApp.current.times
    val ready = !pilot.queueLoading && (pilot.state == PilotState.Idle || pilot.state == PilotState.Paused)
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        val label = if (pilot.queueLoading) "Refreshing…" else "Refresh"
        QuietAction(label, { session.controlPilot(workspace, "refresh") }, enabled = ready)
        pilot.queueLoadedAt?.let { Muted("Updated ${times.clock(it)}") }
    }
}

@Composable
private fun ResultRow(result: PilotResult) {
    val open = rememberLinkOpener()
    val color = when (result.kind) {
        "merged", "pr_open" -> Creso.colors.accent
        "blocked" -> Creso.colors.warn
        "failed" -> Creso.colors.danger
        else -> Creso.colors.muted
    }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 4.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Badge(result.label, color)
        Column(Modifier.weight(1f)) {
            Text("#${result.number} ${result.title}")
            val detail = listOfNotNull(result.provider, result.detail.ifEmpty { null }).joinToString(" · ")
            if (detail.isNotEmpty()) Muted(detail)
        }
        result.url?.let { url -> QuietAction("Open", { open(url) }, description = "Open #${result.number}") }
    }
}

@Composable
private fun TestCard(test: ManualTest) {
    var open by rememberSaveable(test.heading) { mutableStateOf(false) }
    Card {
        Text(
            (if (test.tested) "✓ " else "") + test.heading,
            Modifier.fillMaxWidth().heightIn(min = 32.dp).clickable(
                enabled = test.body.isNotEmpty(),
                onClickLabel = if (open) "Hide" else "Show",
                role = Role.Button,
            ) { open = !open },
            color = if (test.tested) Creso.colors.muted else Color.Unspecified,
            fontWeight = FontWeight.SemiBold,
        )
        if (open) MarkdownView(test.body)
    }
}

// Routines

@Composable
fun RoutinesTab(session: ComputerSession, workspace: String, routines: List<Routine>?) {
    if (routines == null) return EmptyState("Routines are loading for this project…")
    TabList {
        note("hint", "Create and edit routines on the computer.")
        if (routines.isEmpty()) item("empty") { EmptyState("No routines in this project yet.") }
        items(routines, key = { it.id }) { RoutineCard(session, workspace, it) }
    }
}

@Composable
private fun RoutineCard(session: ComputerSession, workspace: String, routine: Routine) {
    val times = LocalApp.current.times
    val last = routine.lastRun
    Card {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                routine.name, Modifier.weight(1f),
                color = if (routine.paused) Creso.colors.muted else Creso.colors.text, fontWeight = FontWeight.SemiBold,
            )
            when {
                routine.paused -> Badge("Paused", Creso.colors.muted)
                last != null -> Badge(last.label, runColor(last.result))
            }
        }
        Muted(routine.schedule)
        Muted(nextRunText(routine, times))
        if (last != null) Muted("Last run: ${lastRunText(last, times)}")
        val chat = last?.chatId ?: routine.chatIds.firstOrNull()
        if (chat != null) QuietAction("Open Last Chat", { session.openChat(ChatRef(workspace, chat)) })
    }
}

@Composable
private fun runColor(result: String): Color = when (result) {
    "running", "done" -> Creso.colors.accent
    "failed" -> Creso.colors.danger
    "skipped" -> Creso.colors.warn
    else -> Creso.colors.muted
}
