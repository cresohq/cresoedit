package dev.creso.edit.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.AccountUsage
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.UsageLimit
import dev.creso.edit.logic.Usage
import dev.creso.edit.session.ComputerSession
import kotlinx.coroutines.delay

/** Usage limits of every agent account on the computer. */
@Composable
fun UsageSheet(session: ComputerSession, onClose: () -> Unit) {
    val app = LocalApp.current
    val times = app.times
    var accounts by remember { mutableStateOf<List<AccountUsage>?>(null) }
    var receivedAt by remember { mutableLongStateOf(0L) }
    var problem by remember { mutableStateOf<String?>(null) }
    var reading by remember { mutableStateOf(true) }

    /** Counts the taps on Refresh; 0 is the first load. */
    var refreshes by remember { mutableIntStateOf(0) }
    val now by rememberNow()

    LaunchedEffect(session, refreshes, app.isForeground) {
        if (!app.isForeground) return@LaunchedEffect
        reading = true
        try {
            var loaded = if (refreshes == 0) session.api.accountUsage() else session.api.refreshAccountUsage()
            while (true) {
                accounts = loaded
                receivedAt = times.nowSecs()
                problem = null
                // The computer reads old values again in the background: ask until it is done.
                if (loaded.none { it.refreshing }) break
                delay(POLL_TIME)
                loaded = session.api.accountUsage()
            }
        } catch (error: ApiException) {
            problem = error.message
            accounts = accounts?.map { it.copy(refreshing = false) }
        } finally {
            reading = false
        }
    }

    Sheet("Usage", onClose, actions = {
        QuietAction(if (reading) "Refreshing…" else "Refresh", { refreshes += 1 }, enabled = !reading)
    }) {
        problem?.let { Banner(it) }
        val list = accounts
        if (list == null) {
            if (problem == null) EmptyState("Reading usage limits…")
            return@Sheet
        }
        if (list.isEmpty()) EmptyState("None of your agent accounts reports usage limits.")
        for ((provider, group) in list.groupBy { it.providerLabel }) {
            Heading(provider)
            for (account in group) AccountCard(account, maxOf(now, receivedAt), receivedAt)
        }
    }
}

private const val POLL_TIME = 2_000L

@Composable
private fun AccountCard(account: AccountUsage, now: Long, receivedAt: Long) {
    Card {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(account.accountLabel, Modifier.weight(1f, fill = false), fontWeight = FontWeight.SemiBold)
            account.planLabel?.let { Chip(it) }
        }
        for (limit in account.limits) LimitBar(Usage.current(limit, now))
        val note = Usage.note(account)
        val age = Usage.ageText(account.ageSecs?.plus(now - receivedAt))
        val state = note ?: listOfNotNull(age, "Refreshing…".takeIf { account.refreshing }).joinToString(" · ")
        if (state.isNotEmpty()) Muted(state)
    }
}

@Composable
private fun LimitBar(limit: UsageLimit) {
    val times = LocalApp.current.times
    val percent = Usage.percent(limit)
    val reset = Usage.resetText(limit, times)
    val color = usageColor(Usage.level(limit.usedPercent))
    val spoken = listOfNotNull(limit.label, "$percent% used", reset).joinToString(", ")
    Column(Modifier.semantics(mergeDescendants = true) { contentDescription = spoken }, Arrangement.spacedBy(4.dp)) {
        Row {
            Text(limit.label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            Muted("$percent% used")
        }
        LinearProgressIndicator(
            { (limit.usedPercent / 100).toFloat().coerceIn(0f, 1f) }, Modifier.fillMaxWidth().height(6.dp), color, Creso.colors.elevated, drawStopIndicator = {},
        )
        if (reset != null) Muted(reset)
    }
}
