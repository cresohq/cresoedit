package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.HostTheme
import dev.creso.edit.logic.Appearance
import dev.creso.edit.logic.Licenses
import dev.creso.edit.logic.ThemeMode
import dev.creso.edit.session.Computer
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.ComputerStatus

/** Shows the open sheet or dialog. */
@Composable
fun Overlays() {
    val navigator = LocalNavigator.current
    val session = LocalApp.current.session
    val overlay = navigator.overlay ?: return
    val close = { navigator.close(overlay) }
    when (overlay) {
        Overlay.Settings -> SettingsSheet(session, close)
        Overlay.Computers -> ComputersSheet(close)
        Overlay.Licenses -> LicensesSheet(close)
        is Overlay.License -> LicenseSheet(overlay.notice, close)
        is Overlay.Rename -> RenameDialog(overlay.computer, close)
        is Overlay.Confirm -> ConfirmDialog(overlay, close)
        else -> if (session != null) SessionOverlay(session, overlay, close)
    }
}

@Composable
private fun SessionOverlay(session: ComputerSession, overlay: Overlay, close: () -> Unit) {
    when (overlay) {
        Overlay.Usage -> UsageSheet(session, close)
        Overlay.CallOptions -> CallOptionsSheet(close)
        is Overlay.NewChat -> NewChatSheet(session, overlay.workspace, close)
        is Overlay.Options -> OptionsSheet(session, overlay.chat, close)
        is Overlay.Provider -> ProviderSheet(session, overlay.chat, close)
        is Overlay.Account -> AccountSheet(session, overlay.chat, close)
        is Overlay.Plan -> PlanSheet(session, overlay, close)
        is Overlay.EditQueued -> EditQueuedSheet(session, overlay, close)
        is Overlay.RenameChat -> RenameChatDialog(session, overlay, close)
        else -> Unit
    }
}

@Composable
private fun ConfirmDialog(confirm: Overlay.Confirm, onClose: () -> Unit) {
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(confirm.title) },
        text = { Text(confirm.text) },
        confirmButton = {
            FilledAction(confirm.button, {
                onClose()
                confirm.onConfirm()
            }, color = if (confirm.dangerous) Creso.colors.danger else Creso.colors.accent)
        },
        dismissButton = { QuietAction("Cancel", onClose) },
        containerColor = Creso.colors.surface,
    )
}

// Computers

@Composable
private fun ComputersSheet(onClose: () -> Unit) {
    val app = LocalApp.current
    val navigator = LocalNavigator.current
    LaunchedEffect(app, app.isForeground, app.computers.size) { if (app.isForeground) app.watchOthers() }
    Sheet("Computers", onClose) {
        for (computer in app.computers) {
            ComputerRow(computer, app.status(computer), computer.id == app.selectedId) {
                app.select(computer.id)
                onClose()
            }
        }
        for (computer in app.connections.missing) MissingRow(computer.name) {
            if (computer.refuses) "Does not let this ${app.platform.device.word} in by itself. Pair it with its own code."
            else "Does not answer yet. It is added by itself as soon as it does."
        }
        for ((first, second) in app.connections.apart) MissingRow("${first.name} and ${second.name}") {
            "Not connected with each other yet. That happens by itself when both are on and reach each other."
        }
        FilledAction("Pair Another Computer", { navigator.pair() }, Modifier.fillMaxWidth(), icon = Icons.Plus)
        if (app.computers.none { it.isDemo }) {
            QuietAction("Add the Demo", {
                app.openDemo()
                onClose()
            }, Modifier.fillMaxWidth())
        }
    }
}

/** A connection that is not there yet. */
@Composable
private fun MissingRow(name: String, text: () -> String) {
    Column(Modifier.fillMaxWidth().clip(CardShape).background(Creso.colors.elevated).padding(12.dp)) {
        Text(name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Muted(text())
    }
}

@Composable
private fun ComputerRow(computer: Computer, status: ComputerStatus, selected: Boolean, onSelect: () -> Unit) {
    val app = LocalApp.current
    val navigator = LocalNavigator.current
    Column(Modifier.clip(CardShape).background(if (selected) Creso.colors.accent.soft() else Creso.colors.elevated)) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable(role = Role.RadioButton, onClick = onSelect)
                .semantics { this.selected = selected }.padding(start = 12.dp, top = 8.dp, bottom = 8.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Dot(statusColor(status), size = 10)
            Column(Modifier.weight(1f)) {
                Text(computer.name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val way = app.way(computer)
                val address = when {
                    computer.isDemo -> "Sample chats"
                    computer.isSmart -> way?.label ?: "Smart Connect"
                    else -> computer.address.substringAfter("://")
                }
                Muted("${statusText(status)} · $address")
                if (way != null) Muted(way.explained)
            }
            IconAction(Icons.Edit, "Rename ${computer.name}", { navigator.open(Overlay.Rename(computer.id)) })
            IconAction(Icons.Trash, "Remove ${computer.name}", {
                navigator.open(
                    Overlay.Confirm(
                        "Remove ${computer.name}?",
                        if (computer.isDemo) "The sample chats go away. You can add the demo again."
                        else "This ${app.platform.device.word} loses access to it. To use it again, pair it from Settings → Remote in CresoEdit.",
                        "Remove", dangerous = true,
                    ) { app.remove(computer.id) },
                )
            })
        }
        if (status == ComputerStatus.Revoked) {
            QuietAction("Pair Again", { navigator.pairAgain(computer) }, Modifier.padding(start = 12.dp, bottom = 8.dp))
        } else if (selected) {
            app.ways.onlyRelay(computer)?.let { onlyRelay ->
                Box(Modifier.padding(start = 12.dp, end = 12.dp, bottom = 8.dp)) {
                    SwitchRow("Use Only the Relay (Test)", "Takes no other way, even when a better one is there.", onlyRelay) {
                        app.ways.useOnlyRelay(computer, it)
                    }
                }
            }
        }
    }
}

@Composable
private fun RenameDialog(id: String, onClose: () -> Unit) {
    val app = LocalApp.current
    val computer = app.computers.find { it.id == id } ?: return
    var name by remember { mutableStateOf(computer.name) }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text("Rename Computer") },
        text = {
            OutlinedTextField(
                name, { name = it.take(48) }, singleLine = true, label = { Text("Name") },
                supportingText = { Text("Leave it empty to use the computer's own name.") },
            )
        },
        confirmButton = {
            TextButton({
                app.rename(id, name.takeIf { it.trim() != computer.hostName }.orEmpty())
                onClose()
            }) { Text("Save") }
        },
        dismissButton = { TextButton(onClose) { Text("Cancel") } },
        containerColor = Creso.colors.surface,
    )
}

// Settings

@Composable
private fun SettingsSheet(session: ComputerSession?, onClose: () -> Unit) {
    val app = LocalApp.current
    val navigator = LocalNavigator.current
    val open = rememberLinkOpener()
    Sheet("Settings", onClose) {
        app.selected?.let { computer ->
            Card {
                Text(computer.name, fontWeight = FontWeight.SemiBold)
                val device = session?.me?.deviceLabel?.ifEmpty { null }?.let { "This device: $it · " }.orEmpty()
                Muted(device + statusText(app.status(computer)))
                QuietAction("Computers", { navigator.open(Overlay.Computers) }, icon = Icons.Computer)
            }
        }
        app.selected?.let { NotificationSettings(app, it, session?.me) }
        AppearancePicker(session)
        SwitchRow("Message Times", "Shows when each message was written.", app.appearance.messageTimes, app.appearance::showMessageTimes)
        SwitchRow(
            "Read Replies to Dictated Messages", "Reads the answer aloud while its chat is open.",
            app.appearance.readReplies, app.appearance::readReplies,
        )
        UpdateSettings(app.updates)
        QuietAction("Privacy Policy", { open(Licenses.PRIVACY_URL) }, Modifier.fillMaxWidth())
        QuietAction("Licenses", { navigator.open(Overlay.Licenses) }, Modifier.fillMaxWidth())
    }
}

@Composable
fun SwitchRow(title: String, text: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp))
            .toggleable(checked, role = Role.Switch, onValueChange = onChange),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title)
            Muted(text)
        }
        Switch(checked, onCheckedChange = null)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AppearancePicker(session: ComputerSession?) {
    val look = LocalApp.current.appearance
    var choosing by remember { mutableStateOf(look.mode == ThemeMode.Chosen) }
    Heading("Appearance")
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        val modes = listOf(ThemeMode.Desktop to "Computer", ThemeMode.System to "System", ThemeMode.Chosen to "Choose")
        modes.forEachIndexed { index, (mode, label) ->
            val selected = if (choosing) mode == ThemeMode.Chosen else mode == look.mode
            SegmentedButton(
                selected,
                onClick = {
                    choosing = mode == ThemeMode.Chosen
                    // Without an earlier pick, "Choose" waits for one before it changes anything.
                    if (!choosing || look.chosen != null) look.follow(mode)
                },
                shape = SegmentedButtonDefaults.itemShape(index, modes.size),
            ) { Text(label, maxLines = 1) }
        }
    }
    if (choosing) ThemeList(session)
}

@Composable
private fun ThemeList(session: ComputerSession?) {
    val app = LocalApp.current
    val look = app.appearance
    val themes by produceState<List<HostTheme>?>(null, session) {
        value = try {
            session?.api?.themes()?.filter { Appearance.paletteOf(it) != null }?.also(look::refresh).orEmpty()
        } catch (_: ApiException) {
            emptyList()
        }
    }
    val list = themes
    when {
        list == null -> Muted("Loading themes…")
        list.isEmpty() -> Muted("The computer sent no themes. Check the connection, or update CresoEdit there.")
        else -> for ((title, group) in listOf("Dark" to list.filter { it.dark }, "Light" to list.filter { !it.dark })) {
            if (group.isNotEmpty()) Heading(title)
            for (theme in group) {
                ThemeRow(theme, look.mode == ThemeMode.Chosen && look.chosen?.id == theme.id, app.selected?.theme?.id == theme.id) {
                    look.choose(theme)
                }
            }
        }
    }
}

@Composable
private fun ThemeRow(theme: HostTheme, selected: Boolean, onComputer: Boolean, onPick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp))
            .background(if (selected) Creso.colors.accent.soft() else Creso.colors.elevated)
            .clickable(role = Role.RadioButton, onClick = onPick).semantics { this.selected = selected }.padding(horizontal = 12.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
            for (color in listOf(theme.background, theme.surface, theme.accent, theme.text)) {
                Dot(Appearance.parseColor(color)?.let(::Color) ?: Color.Transparent, size = 14)
            }
        }
        Text(theme.name.ifEmpty { theme.id }, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        if (onComputer) Icon(Icons.Computer, "On the computer now", Modifier.size(16.dp), Creso.colors.muted)
        if (selected) Icon(Icons.Check, null, Modifier.size(18.dp), Creso.colors.accent)
    }
}
