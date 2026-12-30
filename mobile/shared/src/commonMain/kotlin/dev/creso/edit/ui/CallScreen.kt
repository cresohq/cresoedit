package dev.creso.edit.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.CallAnswer
import dev.creso.edit.api.CallRequest
import dev.creso.edit.api.CallSpeaker
import dev.creso.edit.call.CallLine
import dev.creso.edit.call.CallStatus
import dev.creso.edit.call.LiveCall
import dev.creso.edit.live.ChatRef
import dev.creso.edit.session.AppController
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.ComputerSession
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Title of the chat of [call], as far as it is known here. */
private fun AppController.titleOf(call: LiveCall): String = session?.titleOf(call.chat).orEmpty()

/** Shows the Live call instead of [content], or above it a strip that leads back to the call. */
@Composable
fun WithCall(app: AppController, content: @Composable () -> Unit) {
    val call = app.calls.current
    if (call != null && app.calls.isShown) {
        CallScreen(app, call)
        return
    }
    if (call == null || call.status == CallStatus.Ended) {
        content()
        return
    }
    val top = WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().background(Creso.colors.accent.soft())
                .clickable(onClickLabel = "Return to the call", role = Role.Button) { app.calls.show() }
                .windowInsetsPadding(top).heightIn(min = 44.dp).padding(horizontal = 16.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            Icon(Icons.Live, null, Modifier.size(18.dp), Creso.colors.accent)
            val title = app.titleOf(call).ifEmpty { "Live" }
            Text(title, Modifier.weight(1f), fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Muted(statusText(call.status), maxLines = 1)
            Icon(Icons.Right, null, Modifier.size(18.dp), Creso.colors.muted)
        }
        Box(Modifier.weight(1f).consumeWindowInsets(top)) { content() }
    }
}

@Composable
private fun CallScreen(app: AppController, call: LiveCall) {
    val navigator = LocalNavigator.current
    BackHandler { app.calls.hide() }
    Column(
        Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconAction(Icons.Back, "Back", app.calls::hide)
            Column(Modifier.weight(1f)) {
                Text("Live", Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Muted(listOf(app.titleOf(call), call.agent).filter { it.isNotEmpty() }.joinToString(" · "), maxLines = 1)
            }
            IconAction(Icons.Chat, "Open chat", {
                app.session?.openChat(call.chat)
                app.calls.hide()
            })
            IconAction(Icons.Sliders, "Live options", { navigator.open(Overlay.CallOptions) })
        }
        Transcript(call, Modifier.weight(1f).widthIn(max = 720.dp).fillMaxWidth())
        Column(
            Modifier.widthIn(max = 720.dp).fillMaxWidth().padding(start = 12.dp, top = 8.dp, end = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            val session = app.session
            if (session != null) call.request?.let { RequestCard(session, it, call.requests.size - 1) }
            call.problem?.let { Banner(it) }
        }
        CallState(call)
        // Interrupting only silences the voice, so stopping the work has a button of its own.
        if (call.isWorking) QuietAction("Stop Work", call::stopWork, Modifier.padding(top = 12.dp), icon = Icons.Stop)
        CallButtons(app, call)
    }
}

@Composable
private fun Transcript(call: LiveCall, modifier: Modifier) {
    val state = rememberLazyListState()
    val lines = call.lines
    LaunchedEffect(lines.size, lines.lastOrNull()?.text, call.hearing) {
        state.animateScrollToItem(0)
    }
    // From the bottom up, so the newest line stays in view when the space gets smaller.
    LazyColumn(
        modifier.padding(horizontal = 16.dp),
        state,
        reverseLayout = true,
        verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.Bottom),
    ) {
        if (call.hearing.isNotEmpty()) item("hearing") { Text(call.hearing, color = Creso.colors.muted) }
        items(lines.asReversed(), key = { it.id }) { LineView(it) }
    }
}

@Composable
private fun LineView(line: CallLine) {
    val (name, color) = when (line.who) {
        CallSpeaker.You -> "You" to Creso.colors.accent
        CallSpeaker.Agent -> "Agent" to Creso.colors.muted
        CallSpeaker.Host -> "CresoEdit" to Creso.colors.warn
    }
    Column(Modifier.fillMaxWidth()) {
        Text(name, color = color, style = MaterialTheme.typography.labelMedium)
        Text(line.text)
    }
}

// What an agent asks for

/** How long the buttons of a new card do nothing. */
private const val NEW_CARD_MS = 700L

@Composable
private fun RequestCard(session: ComputerSession, request: CallRequest, others: Int) {
    val scope = rememberCoroutineScope()
    val actions = remember(session) { ChatActions(session) }
    val app = LocalApp.current
    val chat = ChatRef(request.workspaceId, request.chatId)
    var busy by remember(request.id) { mutableStateOf(false) }
    // A card that takes the place of another one must not get the tap meant for that one.
    var isNew by remember(request.id) { mutableStateOf(true) }
    LaunchedEffect(request.id) {
        delay(NEW_CARD_MS)
        isNew = false
    }
    fun answer(accepted: Boolean) {
        val option = if (accepted) request.allowOption else request.rejectOption
        busy = true
        scope.launch {
            val taken = when {
                request.plan -> actions.answerPlan(chat, request.requestId, accepted)
                option != null -> actions.answerPermission(chat, request.requestId, option)
                else -> false
            }
            if (!taken) busy = false
        }
    }
    Card {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Muted("${request.project} · ${request.chat}", Modifier.weight(1f), maxLines = 1)
            QuietAction("Open Chat", {
                session.openChat(chat)
                app.calls.hide()
            })
        }
        Text(request.title, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, fontWeight = FontWeight.SemiBold)
        RequestDetail(request)
        if (request.answer == CallAnswer.Computer) {
            Muted("You can only answer this on the computer.")
        } else {
            val hint = if (request.answer == CallAnswer.Voice) "Say yes or no, or tap." else "This needs a tap."
            Muted(if (others > 0) "$hint $others more waiting." else hint)
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
                val canAllow = request.plan || request.allowOption != null
                val canReject = request.plan || request.rejectOption != null
                FilledAction("Allow", { answer(true) }, Modifier.weight(1f), !busy && !isNew && canAllow, Creso.colors.ok)
                FilledAction("Reject", { answer(false) }, Modifier.weight(1f), !busy && !isNew && canReject, Creso.colors.danger)
            }
        }
    }
}

@Composable
private fun ColumnScope.RequestDetail(request: CallRequest) {
    if (request.detail.isEmpty() || request.detail == request.title) return
    Text(
        request.detail, Modifier.heightIn(max = 160.dp).verticalScroll(rememberScrollState()),
        fontFamily = if (request.plan) null else FontFamily.Monospace,
        style = MaterialTheme.typography.bodySmall,
    )
}

// State and buttons

private fun statusText(status: CallStatus): String = when (status) {
    CallStatus.Connecting -> "Connecting…"
    CallStatus.Reconnecting -> "Connection lost. Trying again…"
    CallStatus.Listening -> "Listening"
    CallStatus.Muted -> "Microphone off"
    CallStatus.OnHold -> "On hold"
    CallStatus.Working -> "Working…"
    CallStatus.Speaking -> "Speaking"
    CallStatus.Ended -> "Call ended"
}

@Composable
private fun CallState(call: LiveCall) {
    // Who speaks before the microphone is open is not heard.
    val isOpening = call.status == CallStatus.Listening && !call.isMicrophoneOpen
    val color = if (isOpening) Creso.colors.muted else when (call.status) {
        CallStatus.Listening -> Creso.colors.ok
        CallStatus.Working, CallStatus.Speaking -> Creso.colors.accent
        CallStatus.Reconnecting, CallStatus.OnHold -> Creso.colors.warn
        CallStatus.Connecting, CallStatus.Muted, CallStatus.Ended -> Creso.colors.muted
    }
    Row(
        Modifier.padding(top = 12.dp).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Dot(color, size = 12)
        Text(if (isOpening) "One moment…" else statusText(call.status), style = MaterialTheme.typography.titleMedium)
    }
}

@Composable
private fun CallButtons(app: AppController, call: LiveCall) {
    val row = Modifier.fillMaxWidth().padding(vertical = 16.dp)
    if (call.status == CallStatus.Ended) {
        Row(row, Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally)) {
            QuietAction("Close", app.calls::hide)
            FilledAction("Continue", {
                val computer = app.selected
                val session = app.session
                if (computer != null && session != null) app.calls.open(computer, session, call.chat)
            })
        }
        return
    }
    Row(row, Arrangement.SpaceEvenly, Alignment.Top) {
        val muted = call.isMuted
        RoundAction(
            if (muted) Icons.MicrophoneOff else Icons.Microphone, if (muted) "Unmute" else "Mute",
            if (muted) Creso.colors.warn else Creso.colors.elevated, onClick = { call.mute(!muted) },
        )
        if (call.status == CallStatus.OnHold) {
            RoundAction(Icons.Live, "Resume", Creso.colors.accent, onClick = call::resume)
        } else {
            val talks = call.status == CallStatus.Speaking || call.status == CallStatus.Working
            RoundAction(Icons.Hand, "Interrupt", Creso.colors.accent, enabled = talks, onClick = call::interrupt)
        }
        RoundAction(Icons.HangUp, "Hang Up", Creso.colors.danger, onClick = call::hangUp)
    }
}

@Composable
private fun RoundAction(icon: ImageVector, label: String, color: Color, enabled: Boolean = true, onClick: () -> Unit) {
    val shown = if (enabled) color else Creso.colors.elevated
    Column(
        Modifier.widthIn(min = 88.dp).clickable(enabled, role = Role.Button, onClick = onClick),
        Arrangement.spacedBy(6.dp),
        Alignment.CenterHorizontally,
    ) {
        Box(Modifier.size(64.dp).clip(CircleShape).background(shown), Alignment.Center) {
            Icon(icon, null, Modifier.size(28.dp), if (enabled) Creso.colors.on(shown) else Creso.colors.muted)
        }
        Text(label, style = MaterialTheme.typography.labelMedium, color = Creso.colors.muted, textAlign = TextAlign.Center)
    }
}
