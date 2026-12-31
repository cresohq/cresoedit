package dev.creso.edit.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.AssistChipDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.ChatHead
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ImageLimits
import dev.creso.edit.logic.TypedWord
import dev.creso.edit.platform.PickedImages
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.Composer
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.OpenChat
import dev.creso.edit.session.Suggestions
import dev.creso.edit.session.Take
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.datetime.LocalTime

/** The message field with pictures, picked files, the list for `/` and `@`, "Plan for later", Stop, and Send. [tight] leaves out what can wait. */
@Composable
fun MessageField(
    session: ComputerSession,
    chat: OpenChat,
    head: ChatHead,
    actions: ChatActions,
    follow: FollowState,
    suggestions: Suggestions,
    tight: Boolean,
) {
    val app = LocalApp.current
    val navigator = LocalNavigator.current
    val scope = rememberCoroutineScope()
    val composer = chat.composer
    val canPlan = session.canPlan
    val planTime = session.planTime(composer)
    var focused by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    val picks = suggestions.isOpen
    LaunchedEffect(suggestions, suggestions.word, suggestions.isClosed) { suggestions.follow(suggestions.word) }

    fun attach(read: suspend () -> PickedImages) {
        scope.launch { actions.attach(chat, read) }
    }

    fun send() {
        if (planTime == null) follow.following = true
        actions.send(chat) { confirmed ->
            navigator.open(
                Overlay.Confirm(
                    "Send again?", "You sent almost the same message to this chat a moment ago.", "Send Again", onConfirm = confirmed,
                ),
            )
        }
    }

    /** Enter on a real keyboard picks or sends; the on-screen one starts a new line. */
    fun enter() {
        val first = suggestions.first
        when {
            first != null -> suggestions.pick(first)
            // Half a word must not go out while its list is on the way.
            !suggestions.isLooking -> send()
        }
    }

    // What is open above the chat has fields of its own, and Enter ends a word that is still being composed.
    val takesEnter = focused && navigator.overlay == null && navigator.sheets == 0 && composer.input.composition == null &&
        composer.speech?.stage != Take.Stage.Recording
    app.platform.enterKey?.Handle(takesEnter, ::enter)

    Column(Modifier.fillMaxWidth().padding(horizontal = LocalChatInset.current, vertical = 8.dp), Arrangement.spacedBy(6.dp)) {
        SendingNote(composer)
        ReadingStrip(session, chat.ref)
        val speech = composer.speech
        if (speech != null) TakeStrip(session, chat, speech, ::send)
        // Measured last, so the message field stays on the screen however long the list is.
        SuggestionList(suggestions, Modifier.weight(1f, fill = false).heightIn(max = LIST_HEIGHT))
        if (!tight || !picks) {
            PendingImages(composer.images) { composer.images.remove(it) }
            PickedChips(composer)
        }
        if (planTime != null) {
            PlanRow(composer, planTime)
        } else if (canPlan && !tight && !picks && (focused || !composer.isEmpty)) {
            // Above the field and only while writing, so that the field keeps its width.
            PlanButton(composer)
        }
        if (speech?.stage == Take.Stage.Recording) {
            RecordingBar(session, chat, speech, ::send)
            return@Column
        }
        Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            AddButton(
                composer,
                (::attach).takeIf { head.supportsImages != false },
                listOfNotNull(
                    ChatMenuEntry("Commands and Skills", Icons.Skill) {
                        suggestions.open(TypedWord.Kind.Command)
                        focus.requestFocus()
                    }.takeIf { session.offersCommands },
                    ChatMenuEntry("Project Files", Icons.File) {
                        suggestions.open(TypedWord.Kind.File)
                        focus.requestFocus()
                    }.takeIf { session.offersFiles },
                ),
            )
            app.platform.images.PasteTarget(::attach) { modifier ->
                OutlinedTextField(
                    composer.input,
                    { composer.edit(it, app.times.now()) },
                    modifier.weight(1f).focusRequester(focus).onFocusChanged { focused = it.isFocused }.onPreviewKeyEvent { event ->
                        val isDown = event.type == KeyEventType.KeyDown
                        val enters = isDown && event.key == Key.Enter && !event.isShiftPressed
                        val closes = isDown && event.key == Key.Escape && picks
                        if (enters) enter()
                        if (closes) suggestions.close()
                        enters || closes
                    },
                    placeholder = { Text("Message agent…") },
                    trailingIcon = if (session.me?.dictation == true && speech == null) {
                        { IconAction(Icons.Microphone, "Dictate", { app.dictation.start(session, chat) }) }
                    } else {
                        null
                    },
                    maxLines = 6,
                    shape = RoundedCornerShape(16.dp),
                    keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
                )
            }
            if (head.summary.runState.isBusy || head.summary.usageLimitContinueAtSecs != null) {
                RoundButton(Icons.Stop, "Stop", Creso.colors.danger) { actions.cancelTurn(chat.ref) }
            }
            val planning = planTime != null
            RoundButton(if (planning) Icons.Clock else Icons.Send, if (planning) "Plan" else "Send", Creso.colors.accent, !composer.isEmpty) { send() }
        }
    }
}

/** Tells that a message is still on its way, but only when the computer takes long to answer. */
@Composable
private fun SendingNote(composer: Composer) {
    val sending = composer.unconfirmed > 0
    var slow by remember { mutableStateOf(false) }
    LaunchedEffect(sending) {
        if (sending) delay(SLOW_SEND_MS)
        slow = sending
    }
    if (slow) {
        Text(
            "Sending…", Modifier.padding(start = 12.dp).semantics { liveRegion = LiveRegionMode.Polite },
            Creso.colors.muted, style = MaterialTheme.typography.bodySmall,
        )
    }
}

private const val SLOW_SEND_MS = 1_000L
private val LIST_HEIGHT = 240.dp

@Composable
internal fun RoundButton(
    icon: ImageVector,
    label: String,
    color: Color,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    FilledIconButton(
        onClick, Modifier.padding(bottom = 4.dp).size(48.dp), enabled,
        colors = IconButtonDefaults.filledIconButtonColors(color, Creso.colors.on(color), Creso.colors.elevated, Creso.colors.muted),
    ) { Icon(icon, label, Modifier.size(22.dp)) }
}

/** The menu for pictures, unless [attach] is `null`, and [more]. */
@Composable
private fun AddButton(
    composer: Composer,
    attach: ((read: suspend () -> PickedImages) -> Unit)?,
    more: List<ChatMenuEntry>,
) {
    if (attach == null && more.isEmpty()) return
    val images = LocalApp.current.platform.images
    var open by remember { mutableStateOf(false) }
    var canPaste by remember { mutableStateOf(false) }

    fun add(read: suspend () -> PickedImages) {
        open = false
        attach?.invoke(read)
    }

    Box {
        IconAction(Icons.Plus, if (more.isEmpty()) "Add images" else "Add to message", {
            canPaste = images.clipboard().hasImage
            open = true
        }, Modifier.padding(bottom = 4.dp))
        DropdownMenu(open, { open = false }, containerColor = Creso.colors.elevated) {
            for (entry in more) {
                DropdownMenuItem(
                    { Text(entry.label) },
                    {
                        open = false
                        entry.onClick()
                    },
                    leadingIcon = { Icon(entry.icon, null) },
                )
            }
            if (attach == null) return@DropdownMenu
            DropdownMenuItem(
                { Text("Photo Library") },
                { add { images.pick(ImageLimits.MAX_IMAGES - composer.images.size) } },
                leadingIcon = { Icon(Icons.Photo, null) }, enabled = composer.images.size < ImageLimits.MAX_IMAGES,
            )
            DropdownMenuItem(
                { Text("Camera") }, { add(images::takePhoto) },
                leadingIcon = { Icon(Icons.Camera, null) }, enabled = composer.images.size < ImageLimits.MAX_IMAGES,
            )
            if (canPaste) {
                DropdownMenuItem(
                    { Text("Paste Image") }, { add(images::paste) },
                    leadingIcon = { Icon(Icons.Paste, null) }, enabled = composer.images.size < ImageLimits.MAX_IMAGES,
                )
            }
        }
    }
}

/** Images that are not sent yet, each with a button to leave it out. */
@Composable
fun PendingImages(images: List<AttachedImage>, onRemove: (AttachedImage) -> Unit) {
    if (images.isEmpty()) return
    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        itemsIndexed(images) { index, image ->
            Box {
                BytesThumbnail(image.bytes, "Image ${index + 1}", Modifier.size(72.dp))
                IconAction(Icons.Close, "Remove image ${index + 1}", { onRemove(image) }, Modifier.align(Alignment.TopEnd).size(32.dp))
            }
        }
    }
}

// Plan for later

@Composable
private fun PlanButton(composer: Composer) {
    var picking by remember { mutableStateOf(false) }
    AssistChip(
        onClick = { picking = true },
        label = { Text("Plan for later") },
        leadingIcon = { Icon(Icons.Clock, null, Modifier.size(16.dp)) },
        shape = CircleShape,
        colors = AssistChipDefaults.assistChipColors(
            containerColor = Creso.colors.elevated, labelColor = Creso.colors.text, leadingIconContentColor = Creso.colors.text,
        ),
        border = BorderStroke(1.dp, Creso.colors.border),
    )
    if (picking) PlanDialog(LocalApp.current.times.defaultPlanTime(), { picking = false }) { composer.planTime = it }
}

@Composable
private fun PlanRow(composer: Composer, time: LocalTime) {
    val times = LocalApp.current.times
    var picking by remember { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        val at = times.nextOccurrence(time)?.let(times::day).orEmpty()
        TextButton({ picking = true }) { Text("Send at $at") }
        TextButton({ composer.planTime = null }) { Text("Send now instead") }
    }
    if (picking) PlanDialog(time, { picking = false }) { composer.planTime = it }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PlanDialog(start: LocalTime, onClose: () -> Unit, onPick: (LocalTime) -> Unit) {
    val state = rememberTimePickerState(start.hour, start.minute, LocalApp.current.platform.uses24HourClock())
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text("Send the message at") },
        text = { TimePicker(state) },
        confirmButton = {
            TextButton({
                onPick(LocalTime(state.hour, state.minute))
                onClose()
            }) { Text("Set Time") }
        },
        dismissButton = { TextButton(onClose) { Text("Cancel") } },
        containerColor = Creso.colors.surface,
    )
}
