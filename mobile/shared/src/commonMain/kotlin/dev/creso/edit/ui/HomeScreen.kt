package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.Badge as CountBadge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.creso.edit.api.Workspace
import dev.creso.edit.logic.Address
import dev.creso.edit.logic.ConnectionPath
import dev.creso.edit.session.AppController
import dev.creso.edit.session.Computer
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.ComputerStatus
import dev.creso.edit.session.HomeTab

/** Projects of the selected computer with their chats, Git, Pilot, and Routines. */
@Composable
fun HomeScreen(modifier: Modifier, sidebar: Boolean) {
    val app = LocalApp.current
    val computer = app.selected ?: return
    val session = app.session
    val status = app.status(computer)
    Column(modifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))) {
        TopBar(computer, status, app.way(computer), session)
        UpdateBanner(app.updates)
        when {
            status == ComputerStatus.Revoked -> RevokedState(computer, Modifier.weight(1f))
            session == null || !session.isLoaded -> ConnectingState(app, computer, status, Modifier.weight(1f))
            else -> {
                if (status != ComputerStatus.Connected) OfflineBanner(app, computer, status)
                Projects(session)
                Box(Modifier.weight(1f)) { TabContent(session) }
                Tabs(session, sidebar)
            }
        }
    }
}

@Composable
private fun TopBar(computer: Computer, status: ComputerStatus, way: ConnectionPath?, session: ComputerSession?) {
    val navigator = LocalNavigator.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp))
                .clickable(onClickLabel = "Switch computer", role = Role.Button) { navigator.open(Overlay.Computers) }
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Dot(statusColor(status), Modifier.semantics { contentDescription = statusText(status) }, size = 10)
            Text(
                computer.name, Modifier.weight(1f, fill = false),
                style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            // A long name makes room for it. "Computers" explains it.
            if (way != null) Muted(way.label, maxLines = 1)
            Icon(Icons.Down, null, Modifier.size(18.dp), Creso.colors.muted)
        }
        if (session?.me?.accountUsage == true) IconAction(Icons.Usage, "Usage limits", { navigator.open(Overlay.Usage) })
        IconAction(Icons.Settings, "Settings", { navigator.open(Overlay.Settings) })
    }
}

fun statusText(status: ComputerStatus): String = when (status) {
    ComputerStatus.Unknown -> "Not checked"
    ComputerStatus.Connecting -> "Connecting…"
    ComputerStatus.Connected -> "Connected"
    ComputerStatus.NotReachable -> "Not reachable"
    ComputerStatus.Revoked -> "Pairing removed"
}

@Composable
fun statusColor(status: ComputerStatus): Color = when (status) {
    ComputerStatus.Unknown -> Creso.colors.muted
    ComputerStatus.Connecting -> Creso.colors.warn
    ComputerStatus.Connected -> Creso.colors.ok
    ComputerStatus.NotReachable, ComputerStatus.Revoked -> Creso.colors.danger
}

/** The app reached nothing yet: say what it is doing or what is wrong. */
@Composable
internal fun ConnectingState(app: AppController, computer: Computer, status: ComputerStatus, modifier: Modifier) {
    if (status == ComputerStatus.NotReachable) {
        val blocked = isBlocked(app, computer)
        val mayBeBlocked = !app.platform.localNetwork.isCertain
        Message(
            "${computer.name} is not reachable",
            when {
                blocked -> AppController.LOCAL_NETWORK_NEEDED
                mayBeBlocked -> "$UNREACHABLE Also check that the system settings allow CresoEdit to use your local network."
                else -> UNREACHABLE
            },
            modifier,
        ) {
            FilledAction("Try Again", app::retry)
            if (blocked || mayBeBlocked) QuietAction("Open System Settings", app.platform.localNetwork::openSettings)
            SwitchComputer(app)
        }
        return
    }
    Column(modifier.fillMaxWidth(), Arrangement.Center, Alignment.CenterHorizontally) {
        CircularProgressIndicator(color = Creso.colors.accent)
        EmptyState("Connecting to ${computer.name}…")
    }
}

private fun isBlocked(app: AppController, computer: Computer): Boolean =
    !app.platform.localNetwork.isGranted && Address.isLocalAddress(computer.address)

@Composable
internal fun RevokedState(computer: Computer, modifier: Modifier) {
    val app = LocalApp.current
    val navigator = LocalNavigator.current
    Message(
        "This device was removed",
        "${computer.name} no longer accepts this ${app.platform.device.word}. Pair it again from Settings → Remote in CresoEdit.",
        modifier,
    ) {
        FilledAction("Pair Again", { navigator.pairAgain(computer) })
        QuietAction("Remove Computer", { app.remove(computer.id) })
        SwitchComputer(app)
    }
}

@Composable
private fun SwitchComputer(app: AppController) {
    val navigator = LocalNavigator.current
    if (app.computers.size > 1) QuietAction("Switch Computer", { navigator.open(Overlay.Computers) })
}

@Composable
private fun Message(title: String, text: String, modifier: Modifier, actions: @Composable () -> Unit) {
    Column(
        modifier.fillMaxWidth().padding(24.dp),
        Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Icon(Icons.Computer, null, Modifier.size(40.dp), Creso.colors.muted)
        Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center)
        Text(text, color = Creso.colors.muted, textAlign = TextAlign.Center)
        actions()
    }
}

const val UNREACHABLE =
    "Is the computer awake, is CresoEdit running with Remote Companion turned on, and are both devices in the same network?"

/** Shown above what was loaded before the connection was lost. */
@Composable
fun OfflineBanner(app: AppController, computer: Computer, status: ComputerStatus) {
    val offline = status == ComputerStatus.NotReachable
    val text = if (offline) "${computer.name} is not reachable. What you see may be out of date." else "Connecting to ${computer.name}…"
    Banner(text, Modifier.padding(horizontal = 12.dp, vertical = 4.dp), if (offline) Creso.colors.danger else Creso.colors.warn) {
        if (offline) QuietAction("Retry", app::retry)
    }
}

@Composable
private fun Projects(session: ComputerSession) {
    if (session.workspaces.isEmpty()) return
    LazyRow(
        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items(session.workspaces, key = { it.id }) { workspace ->
            Project(workspace, workspace.id == session.selectedWorkspace) { session.selectWorkspace(workspace.id) }
        }
    }
}

@Composable
private fun Project(workspace: Workspace, selected: Boolean, onClick: () -> Unit) {
    Row(
        Modifier.heightIn(min = 40.dp).clip(RoundedCornerShape(20.dp))
            .background(if (selected) Creso.colors.accent.soft() else Creso.colors.surface)
            .clickable(role = Role.Tab, onClick = onClick).semantics { this.selected = selected }
            .padding(horizontal = 14.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(workspace.name, color = if (selected) Creso.colors.accent else Creso.colors.text, fontWeight = FontWeight.Medium)
        if (!workspace.windowOpen) {
            Badge("BG", Creso.colors.muted, Modifier.semantics { contentDescription = "No window open on the computer" })
        }
        if (workspace.waitingCount > 0) {
            Badge(
                "${workspace.waitingCount}!", Creso.colors.warn,
                Modifier.semantics { contentDescription = "${workspace.waitingCount} waiting for approval" },
            )
        }
        if (workspace.workingCount > 0) {
            Badge(
                workspace.workingCount.toString(), Creso.colors.accent,
                Modifier.semantics { contentDescription = "${workspace.workingCount} working" },
            )
        }
    }
}

@Composable
private fun TabContent(session: ComputerSession) {
    val workspace = session.selectedWorkspace
    if (workspace == null) {
        EmptyState("No open or pinned CresoEdit projects found.")
        return
    }
    when (session.tab) {
        HomeTab.Chats -> {
            val searchState = session.search.state
            Column {
                if (session.me?.chatSearch == true) SearchField(session.search)
                Box(Modifier.weight(1f)) {
                    if (searchState == null) {
                        ChatList(session, session.chats[workspace]?.active, archived = false)
                        NewChatButton(workspace)
                    } else {
                        SearchResultList(session, searchState)
                    }
                }
            }
        }
        HomeTab.Archive -> ChatList(session, session.chats[workspace]?.archived, archived = true)
        HomeTab.Git -> GitTab(session, session.git[workspace])
        HomeTab.Pilot -> PilotTab(session, workspace, session.pilot[workspace])
        HomeTab.Routines -> RoutinesTab(session, workspace, session.routines[workspace])
    }
}

@Composable
private fun NewChatButton(workspace: String) {
    val navigator = LocalNavigator.current
    Box(Modifier.fillMaxSize().padding(16.dp), Alignment.BottomEnd) {
        ExtendedFloatingActionButton(
            text = { Text("New Chat") },
            // The button hides its text from screen readers and expects the label here.
            icon = { Icon(Icons.Plus, "New Chat") },
            onClick = { navigator.open(Overlay.NewChat(workspace)) },
            containerColor = Creso.colors.accent,
            contentColor = Creso.colors.onAccent,
        )
    }
}

private class TabEntry(val tab: HomeTab, val label: String, val icon: ImageVector, val count: Int)

@Composable
private fun Tabs(session: ComputerSession, sidebar: Boolean) {
    val workspace = session.selectedWorkspace
    val chats = session.chats[workspace]
    val entries = buildList {
        add(TabEntry(HomeTab.Chats, "Chats", Icons.Chat, chats?.active?.size ?: 0))
        add(TabEntry(HomeTab.Archive, "Archive", Icons.Archive, 0))
        add(TabEntry(HomeTab.Git, "Git", Icons.Git, session.workspaces.find { it.id == workspace }?.gitDirtyCount ?: 0))
        add(TabEntry(HomeTab.Pilot, "Pilot", Icons.Pilot, session.pilot[workspace]?.openTests ?: 0))
        if (workspace in session.routines) add(TabEntry(HomeTab.Routines, "Routines", Icons.Routines, 0))
    }
    NavigationBar(containerColor = Creso.colors.surface, tonalElevation = 0.dp) {
        for (entry in entries) {
            NavigationBarItem(
                selected = session.tab == entry.tab,
                onClick = { session.selectTab(entry.tab) },
                icon = {
                    BadgedBox({ if (entry.count > 0) CountBadge(containerColor = Creso.colors.hover, contentColor = Creso.colors.text) { Text(entry.count.toString()) } }) {
                        Icon(entry.icon, null)
                    }
                },
                label = {
                    Text(
                        entry.label, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        autoSize = if (sidebar) TextAutoSize.StepBased(minFontSize = 10.sp, maxFontSize = 12.sp) else null,
                    )
                },
                colors = NavigationBarItemDefaults.colors(
                    selectedIconColor = Creso.colors.accent,
                    selectedTextColor = Creso.colors.accent,
                    indicatorColor = Creso.colors.accent.soft(),
                    unselectedIconColor = Creso.colors.muted,
                    unselectedTextColor = Creso.colors.muted,
                ),
            )
        }
    }
}

/** Padding of the lists below the project strip; leaves room for the New Chat button. */
val ListPadding = PaddingValues(start = 12.dp, end = 12.dp, top = 8.dp, bottom = 88.dp)

fun LazyListScope.note(key: String, text: String) = item(key) { Muted(text, Modifier.padding(horizontal = 4.dp)) }
