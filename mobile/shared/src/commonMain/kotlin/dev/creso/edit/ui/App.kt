package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import dev.creso.edit.logic.Appearance
import dev.creso.edit.logic.Palette
import dev.creso.edit.logic.sidebarWidth
import dev.creso.edit.platform.DeviceKind
import dev.creso.edit.session.AppController
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.Toast
import dev.creso.edit.session.ToastKind
import dev.creso.edit.session.Toasts
import kotlinx.coroutines.delay

/** The colors the app shows right now; the platform also needs them for the system bars. */
@Composable
fun currentPalette(app: AppController): Palette {
    val look = app.appearance
    return Appearance.palette(look.mode, app.selected?.theme, look.chosen, isSystemInDarkTheme())
}

/** The whole app. The platform calls it with the content of its window. */
@Composable
fun CresoApp(app: AppController) {
    val navigator = remember { Navigator() }
    LaunchedEffect(app.calls.returns) { if (app.calls.returns > 0) navigator.uncover() }
    CompositionLocalProvider(LocalApp provides app, LocalNavigator provides navigator) {
        OpenTapped(app, navigator)
        CresoTheme(currentPalette(app)) {
            CompositionLocalProvider(LocalContentColor provides Creso.colors.text) {
                Box(Modifier.fillMaxSize().background(Creso.colors.background).withoutSideMargins(app)) {
                    WithCall(app) {
                        val routineForm = app.session?.routineForm
                        if (routineForm == null) Screens(app, navigator) else RoutineFormScreen(routineForm)
                    }
                    // The only place: on the iPhone, leaving one of two would turn it off for the other as well.
                    if (app.keepsScreenOn) app.platform.display.StayOn()
                    Overlays()
                    // Above everything that was open, which stays as it is until a chat is picked.
                    if (app.incoming.current != null && !isPairing(app, navigator)) ShareSheet(app)
                    if (!isPairing(app, navigator)) NotificationQuestion(app, navigator)
                    navigator.gallery?.let { GalleryView(it) { navigator.gallery = null } }
                    if (navigator.sheets == 0) {
                        // Below the bar with the title and the buttons, which stay readable and tappable.
                        ToastList(
                            app.toasts,
                            Modifier.align(Alignment.TopCenter).windowInsetsPadding(WindowInsets.safeDrawing)
                                .padding(start = 12.dp, top = 60.dp, end = 12.dp, bottom = 12.dp),
                        )
                    }
                }
            }
        }
    }
}

/**
 * On the iPad, Compose counts the system's margins for text as system bars. The app has margins of its
 * own, and its bars reach the edges.
 */
@Composable
private fun Modifier.withoutSideMargins(app: AppController): Modifier =
    if (app.platform.device != DeviceKind.IPad) this
    else consumeWindowInsets(WindowInsets.systemBars.only(WindowInsetsSides.Horizontal))

/** Whether the pairing screen is what the user sees. It tells itself that shared content waits. */
private fun isPairing(app: AppController, navigator: Navigator): Boolean =
    (navigator.pairing != null || app.computers.isEmpty()) && app.session?.routineForm == null &&
        !(app.calls.isShown && app.calls.current != null)

@Composable
private fun Screens(app: AppController, navigator: Navigator) {
    val pairing = navigator.pairing
    if (pairing != null || app.computers.isEmpty()) {
        val canLeave = app.computers.isNotEmpty()
        PairScreen(address = pairing.orEmpty(), onLeave = { navigator.pairing = null }, canLeave = canLeave)
        return
    }
    // Turning the device or changing the size of the window moves them: they keep where they are scrolled to.
    val home = remember { movableContentOf<Modifier, Boolean> { modifier, sidebar -> HomeScreen(modifier, sidebar) } }
    val openChat = remember {
        movableContentOf<ComputerSession, OpenChat, Sidebar?> { session, chat, sidebar ->
            key(chat) {
                CompositionLocalProvider(LocalChatInset provides if (sidebar == null) 12.dp else 16.dp) {
                    ChatScreen(session, chat, sidebar)
                }
            }
        }
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val windowWidth = maxWidth
        val twoPanes = windowWidth >= 840.dp && maxHeight >= 480.dp
        val session = app.session
        val chat = session?.openChat
        val sidebar = remember(chat) { Sidebar() }
        when {
            twoPanes -> Row(Modifier.fillMaxSize()) {
                val state = rememberSaveableStateHolder()
                if (sidebar.visible) {
                    state.SaveableStateProvider("sidebar") {
                        home(Modifier.width(sidebarWidth(app.platform.device, windowWidth)).fillMaxHeight(), true)
                    }
                    VerticalDivider(color = Creso.colors.border)
                }
                Box(Modifier.weight(1f).fillMaxHeight()) {
                    if (session != null && chat != null) {
                        openChat(session, chat, sidebar)
                    } else {
                        EmptyState("Select a chat, or start a new one.", Modifier.align(Alignment.Center))
                    }
                }
            }
            session != null && chat != null -> openChat(session, chat, null)
            else -> home(Modifier.fillMaxSize(), false)
        }
        BackHandler(enabled = chat != null) { session?.closeChat() }
    }
}

/** Only an open chat in a wide window has a sidebar button. */
internal class Sidebar {
    var visible by mutableStateOf(true)
        private set

    fun toggle() {
        visible = !visible
    }
}

/** Handles the system's back gesture or button while [enabled]. */
@Composable
fun BackHandler(enabled: Boolean = true, onBack: () -> Unit) {
    NavigationBackHandler(
        state = rememberNavigationEventState(NavigationEventInfo.None),
        isBackEnabled = enabled,
        onBackCompleted = onBack,
    )
}

@Composable
fun ToastList(toasts: Toasts, modifier: Modifier) {
    Column(
        modifier.widthIn(max = 480.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        for (toast in toasts.items) key(toast) { ToastView(toast) { toasts.dismiss(toast) } }
    }
}

@Composable
private fun ToastView(toast: Toast, onDismiss: () -> Unit) {
    val color = when (toast.kind) {
        ToastKind.Info -> Creso.colors.border
        ToastKind.Success -> Creso.colors.ok
        ToastKind.Approval -> Creso.colors.warn
        ToastKind.Error -> Creso.colors.danger
    }
    val shape = RoundedCornerShape(12.dp)
    val app = LocalApp.current
    val navigator = LocalNavigator.current
    Text(
        toast.text,
        Modifier.clip(shape).background(Creso.colors.elevated).border(1.dp, color, shape)
            .clickable {
                onDismiss()
                val action = toast.action ?: return@clickable
                val form = app.session?.routineForm
                if (form != null && toast.opensScreen) leaveRoutineForm(form, navigator, action) else action()
            }
            .semantics { liveRegion = LiveRegionMode.Polite }.padding(horizontal = 14.dp, vertical = 10.dp),
        style = MaterialTheme.typography.bodyMedium,
    )
    LaunchedEffect(toast) {
        delay(if (toast.kind == ToastKind.Approval || toast.action != null) LONG_TOAST else SHORT_TOAST)
        onDismiss()
    }
}

private const val SHORT_TOAST = 4_000L
private const val LONG_TOAST = 8_000L
