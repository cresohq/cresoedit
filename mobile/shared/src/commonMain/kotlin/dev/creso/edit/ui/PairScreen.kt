package dev.creso.edit.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.creso.edit.logic.Address
import dev.creso.edit.logic.PairingLink
import dev.creso.edit.logic.tallestFitting
import dev.creso.edit.resources.Res
import dev.creso.edit.resources.logo
import dev.creso.edit.session.PairingProblem
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import org.jetbrains.compose.resources.painterResource

/** Pairs a computer by QR code or by address and code; the first screen of a new app. */
@Composable
fun PairScreen(address: String, onLeave: () -> Unit, canLeave: Boolean) {
    val app = LocalApp.current
    val scope = rememberCoroutineScope()
    var scanning by rememberSaveable { mutableStateOf(false) }
    var typedAddress by rememberSaveable { mutableStateOf(Address.typed(address)) }
    var code by remember { mutableStateOf(TextFieldValue()) }
    var deviceName by rememberSaveable { mutableStateOf(app.platform.deviceName) }
    var problem by remember { mutableStateOf<PairingProblem?>(null) }
    var busy by remember { mutableStateOf(false) }

    fun pair(target: String, oneTimeCode: String) {
        if (busy) return
        busy = true
        problem = null
        scope.launch {
            try {
                problem = app.pair(target, oneTimeCode, deviceName)
                if (problem == null) onLeave()
            } finally {
                busy = false
            }
        }
    }

    BackHandler(enabled = canLeave && !scanning, onBack = onLeave)
    if (scanning) {
        ScanScreen(
            onClose = { scanning = false },
            onInvitation = { invitation ->
                // Connecting starts only after the text about the relay was there to read.
                scanning = false
                typedAddress = invitation
            },
        ) { link ->
            scanning = false
            typedAddress = Address.typed(link.address)
            // Stays there to try again when the computer did not answer.
            code = TextFieldValue(Address.formatCode(link.code))
            pair(link.address, link.code)
        }
        return
    }
    val relay = remember(typedAddress) { app.platform.smartConnect?.relayOf(typedAddress) }
    val scroll = rememberScrollState()
    val form = remember { BringIntoViewRequester() }
    var typing by remember { mutableStateOf(false) }
    var formWidth by remember { mutableIntStateOf(0) }
    var formHeight by remember { mutableIntStateOf(0) }
    var connectBottom by remember { mutableIntStateOf(0) }
    // The keyboard would cover the buttons below the fields, so the form moves up with it.
    LaunchedEffect(Unit) {
        // With the viewport in the value, every step of the opening keyboard scrolls again.
        snapshotFlow {
            val moves = typing && problem == null
            scroll.viewportSize to if (moves) tallestFitting(scroll.viewportSize, formHeight, connectBottom) else null
        }.collectLatest { (_, height) ->
            if (height != null) form.bringIntoView(Rect(0f, 0f, formWidth.toFloat(), height.toFloat()))
        }
    }
    // The problem is shown at the top and stays in view until the next change to a field.
    LaunchedEffect(problem) { if (problem != null) scroll.animateScrollTo(0) }
    Column(
        Modifier.fillMaxSize().closesKeyboard().windowInsetsPadding(WindowInsets.safeDrawing).verticalScroll(scroll).padding(16.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (canLeave) IconAction(Icons.Back, "Back", onLeave, Modifier.align(Alignment.Start))
        Column(Modifier.widthIn(max = 440.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            if (app.incoming.current != null) {
                Banner("Pair a computer first. What you shared stays here until then.", color = Creso.colors.accent) {
                    QuietAction("Cancel", app.incoming::cancel, description = "Cancel sharing")
                }
            }
            Image(painterResource(Res.drawable.logo), null, Modifier.size(72.dp).align(Alignment.CenterHorizontally))
            Text(
                "Pair a computer",
                Modifier.fillMaxWidth().semantics { heading() },
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.SemiBold,
                textAlign = TextAlign.Center,
            )
            Text(
                "In CresoEdit on your computer, open Settings → Remote, turn on Remote Companion, and scan the QR code.",
                Modifier.fillMaxWidth(),
                color = Creso.colors.muted,
                textAlign = TextAlign.Center,
            )
            Muted(
                "If “Automatically connect my devices” is on there, it also connects with your other computers that have it on. " +
                    "They can then open each other's projects, and one scan brings your next phone or tablet to all of them.",
            )
            problem?.let { Problem(it) }
            FilledAction(
                if (busy) "Pairing…" else "Scan QR Code",
                { scanning = true }, Modifier.fillMaxWidth(), enabled = !busy, icon = Icons.Scan,
            )
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                HorizontalDivider(Modifier.weight(1f), color = Creso.colors.border)
                Muted("or type it in")
                HorizontalDivider(Modifier.weight(1f), color = Creso.colors.border)
            }
            Column(
                Modifier.bringIntoViewRequester(form).onFocusChanged { typing = it.hasFocus }
                    .onSizeChanged { formWidth = it.width; formHeight = it.height },
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                OutlinedTextField(
                    typedAddress, { typedAddress = it; problem = null }, Modifier.fillMaxWidth(),
                    label = { Text(if (app.platform.smartConnect == null) "Address" else "Address or invitation") }, placeholder = { Text("192.168.1.20:4789") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next),
                )
                // An invitation has the code in it.
                if (relay != null) Muted(explainRelay(relay)) else OutlinedTextField(
                    code,
                    {
                        // Moving the cursor calls this too.
                        if (it.text != code.text) problem = null
                        code = formatCode(it)
                    },
                    Modifier.fillMaxWidth(),
                    label = { Text("One-time code") }, placeholder = { Text("XXXX-XXXX-XXXX") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.Characters, autoCorrectEnabled = false,
                        keyboardType = KeyboardType.Password, imeAction = ImeAction.Go,
                    ),
                    keyboardActions = KeyboardActions(onGo = { pair(typedAddress, code.text) }),
                )
                OutlinedTextField(
                    deviceName, { deviceName = it.take(48); problem = null }, Modifier.fillMaxWidth(),
                    label = { Text("Name of this device") }, singleLine = true,
                )
                QuietAction(
                    "Connect", { pair(typedAddress, code.text) },
                    Modifier.fillMaxWidth().onPlaced { connectBottom = it.positionInParent().y.toInt() + it.size.height },
                    enabled = !busy,
                )
                Spacer(Modifier.height(4.dp))
                Card {
                    Text("No computer at hand?", fontWeight = FontWeight.SemiBold)
                    Muted("The demo shows the app with sample chats. Nothing leaves your ${app.platform.device.word}.")
                    QuietAction("Try the Demo", {
                        app.openDemo()
                        onLeave()
                    }, Modifier.fillMaxWidth(), enabled = !busy)
                }
            }
        }
    }
}

private fun explainRelay(relay: String) =
    "This is an invitation of Smart Connect, a test. Where no direct way works, the data goes through the relay $relay. " +
        "It cannot read anything, but it sees the internet addresses of both devices, when they are connected, and how much they send."

@Composable
private fun Problem(problem: PairingProblem) {
    val app = LocalApp.current
    Banner(problem.text) {
        if (problem.needsLocalNetwork) QuietAction("Settings", { app.platform.localNetwork.openSettings() })
    }
}

/** Formats the code and keeps the cursor behind the same character. */
private fun formatCode(typed: TextFieldValue): TextFieldValue {
    val formatted = Address.formatCode(typed.text)
    val before = typed.text.take(typed.selection.end).count { it.isLetterOrDigit() }
    var cursor = 0
    var seen = 0
    while (cursor < formatted.length && seen < before) {
        if (formatted[cursor] != '-') seen += 1
        cursor += 1
    }
    return TextFieldValue(formatted, TextRange(cursor))
}

@Composable
private fun ScanScreen(onClose: () -> Unit, onInvitation: (String) -> Unit, onLink: (PairingLink) -> Unit) {
    val platform = LocalApp.current.platform
    var problem by remember { mutableStateOf<String?>(null) }
    var done by remember { mutableStateOf(false) }
    BackHandler(onBack = onClose)
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        platform.scanner.View(
            Modifier.fillMaxSize(),
            onCode = { text ->
                val link = Address.parsePairingLink(text)
                when {
                    done -> Unit
                    platform.smartConnect?.relayOf(text) != null -> {
                        done = true
                        onInvitation(text.trim())
                    }
                    link == null -> problem = "This is not a CresoEdit pairing code."
                    else -> {
                        done = true
                        onLink(link)
                    }
                }
            },
            onUnavailable = { problem = it },
        )
        Box(Modifier.align(Alignment.Center).size(240.dp).border(3.dp, Color.White, RoundedCornerShape(24.dp)))
        Column(
            Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).padding(16.dp),
            verticalArrangement = Arrangement.SpaceBetween,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                problem ?: "Point the camera at the QR code in Settings → Remote.",
                Modifier.background(Color.Black.copy(alpha = 0.6f), RoundedCornerShape(10.dp)).padding(12.dp),
                color = Color.White,
                textAlign = TextAlign.Center,
            )
            FilledAction("Type the Code Instead", onClose)
        }
    }
}
