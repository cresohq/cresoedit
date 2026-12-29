package dev.creso.edit.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.ProviderModels
import dev.creso.edit.api.RunState
import dev.creso.edit.api.ThinkingLevel
import dev.creso.edit.logic.ChatChoice
import dev.creso.edit.logic.ChatSwitch
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.NewChatForm
import dev.creso.edit.session.OpenChat
import kotlinx.coroutines.launch

// New chat

@Composable
fun NewChatSheet(session: ComputerSession, workspace: String, onClose: () -> Unit) {
    Sheet("New Chat", onClose) {
        WithNewChatForm(session, workspace) { NewChatFields(session, workspace, it, onClose) }
    }
}

/** Shows [content] as soon as the agents of the project are known, or says that there are none. */
@Composable
internal fun WithNewChatForm(session: ComputerSession, workspace: String, content: @Composable (NewChatForm) -> Unit) {
    // The list may be from before an agent was installed.
    var fresh by remember { mutableStateOf(false) }
    LaunchedEffect(workspace) {
        session.reload(workspace).join()
        fresh = true
    }
    val providers = session.chats[workspace]?.providers.orEmpty()
    when {
        !fresh -> CircularProgressIndicator(color = Creso.colors.accent)
        providers.none { it.installed } ->
            EmptyState("No installed and enabled agents found. Check Settings → Providers in CresoEdit.")
        else -> {
            val store = LocalApp.current.platform.settings
            content(remember { NewChatForm(workspace, providers, session.api, store) })
        }
    }
}

@Composable
private fun NewChatFields(session: ComputerSession, workspace: String, form: NewChatForm, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    val actions = remember(session) { ChatActions(session) }
    var busy by remember { mutableStateOf(false) }
    NewChatAgent(form)
    OutlinedTextField(
        form.message, { form.message = it }, Modifier.fillMaxWidth(),
        label = { Text("First message (optional)") }, placeholder = { Text("What should the agent work on?") }, minLines = 3, maxLines = 8,
    )
    FilledAction("Start Chat", {
        val request = form.request()
        if (request != null) {
            busy = true
            scope.launch {
                if (actions.create(workspace, request)) {
                    form.remember()
                    onClose()
                } else {
                    busy = false
                }
            }
        }
    }, Modifier.fillMaxWidth(), enabled = !busy)
}

/** Which agent a new chat gets, with its account, model, and thinking level. */
@Composable
internal fun NewChatAgent(form: NewChatForm) {
    LaunchedEffect(form.provider) { form.loadModels() }
    Select("Provider", form.providers.map { Choice(it, it.displayName) }, form.provider, { it?.let(form::pickProvider) })
    Select("Account", form.profiles.map { Choice(it, it.label) }, form.profile, { form.profile = it })
    Select(
        "Model", listOf(Choice<String?>(null, "Default")) + form.models.map { Choice(it.id, it.label.ifEmpty { it.id }) },
        form.model, form::pickModel, hint = "Loading models…".takeIf { form.loading },
    )
    if (form.levels.isNotEmpty()) {
        Select(
            "Thinking", listOf(Choice<ThinkingLevel?>(null, "Default")) + form.levels.map { Choice(it, it.label) },
            form.level, form::pickLevel,
        )
    }
}

// Model and options of an open chat

@Composable
fun OptionsSheet(session: ComputerSession, chat: OpenChat, onClose: () -> Unit) {
    val head = chat.detail?.head ?: return
    val actions = remember(session) { ChatActions(session) }
    fun set(option: String, value: String, label: String) = actions.setOption(chat.ref, option, value, label)
    Sheet("Model and Options", onClose) {
        val options = head.configOptions.filter { it.choices.isNotEmpty() }
        for (option in options) {
            val label = option.label.ifEmpty { option.id }
            Select(label, option.choices.map { Choice(it.value, it.label.ifEmpty { it.value }) }, option.currentValue, { set(option.id, it, label) })
        }
        val hasModel = options.any(ChatChoice::isModelOption)
        if (!hasModel && head.models.isNotEmpty()) {
            val models = head.models.map { Choice<String?>(it.id, it.displayName.ifEmpty { it.id }) }
            Select("Model", models, head.summary.selectedModel, { id -> id?.let { set("model", it, "Model") } })
        }
        // A chat that has not connected yet reports nothing: offer the computer's lists instead.
        val dormant = !ChatChoice.reportsOptions(head.configOptions, head.models) &&
            head.summary.runState in setOf(RunState.Idle, RunState.Error)
        val needsModel = !hasModel && head.models.isEmpty()
        val needsThinking = dormant && options.none(ChatChoice::isThoughtOption)
        if (needsModel || needsThinking) CatalogOptions(session, chat, head, needsModel, needsThinking, options.isEmpty(), ::set)
    }
}

@Composable
private fun CatalogOptions(
    session: ComputerSession,
    chat: OpenChat,
    head: ChatHead,
    needsModel: Boolean,
    needsThinking: Boolean,
    isAll: Boolean,
    set: (option: String, value: String, label: String) -> Unit,
) {
    var problem by remember { mutableStateOf<String?>(null) }
    val catalog by produceState<ProviderModels?>(null) {
        try {
            value = session.api.providerModels(chat.ref.workspaceId, head.summary.provider)
        } catch (error: ApiException) {
            problem = error.message
        }
    }
    problem?.let { return EmptyState("Could not load the models: $it") }
    val known = catalog ?: return EmptyState("Loading models…")
    var model by remember { mutableStateOf(head.summary.selectedModel) }
    val levels = if (needsThinking) ChatChoice.levels(known, model) else emptyList()
    var level by remember(levels) { mutableStateOf(ChatChoice.find(levels, known.preferredThinking)) }
    if (needsModel && known.models.isNotEmpty()) {
        val listed = known.models.map { Choice<String?>(it.id, it.label.ifEmpty { it.id }) }
        val current = model?.takeIf { id -> listed.none { it.value == id } }?.let { Choice<String?>(it, it) }
        Select("Model", listOfNotNull(current) + listed, model, { id ->
            model = id
            if (id != null) set("model", id, "Model")
        })
    }
    if (levels.isNotEmpty()) {
        Select("Thinking", levels.map { Choice<ThinkingLevel?>(it, it.label) }, level, {
            level = it
            if (it != null) set(it.option, it.value, "Thinking")
        })
    }
    if (isAll && known.models.isEmpty() && levels.isEmpty()) EmptyState("The provider reported no models or options.")
}

// Provider and account

private const val HISTORY_HINT = "Your next message includes recent chat history."

@Composable
fun ProviderSheet(session: ComputerSession, chat: OpenChat, onClose: () -> Unit) {
    val head = chat.detail?.head ?: return
    val options = ChatSwitch.options(head) ?: return
    val scope = rememberCoroutineScope()
    val actions = remember(session) { ChatActions(session) }
    var busy by remember { mutableStateOf(false) }
    Sheet("Provider", onClose) {
        PickRow(head.summary.providerLabel.ifEmpty { "Current provider" }, current = true, onClick = onClose)
        for (choice in options.providers) {
            PickRow(choice.label, current = false, enabled = !busy && options.canSwitch, onClick = {
                busy = true
                scope.launch {
                    actions.switchProvider(chat.ref, choice.provider, choice.label)
                    onClose()
                }
            })
        }
        Muted(HISTORY_HINT)
    }
}

@Composable
fun AccountSheet(session: ComputerSession, chat: OpenChat, onClose: () -> Unit) {
    val options = chat.detail?.head?.let(ChatSwitch::options) ?: return
    val scope = rememberCoroutineScope()
    val actions = remember(session) { ChatActions(session) }
    var busy by remember { mutableStateOf(false) }
    Sheet("Account", onClose) {
        val rows = ChatSwitch.accountRows(options)
        rows.forEachIndexed { index, row ->
            if (row.signIn && rows.getOrNull(index - 1)?.signIn != true) Heading("Sign-in")
            PickRow(row.label, row.current, enabled = row.enabled && !busy, onClick = {
                val request = row.request
                if (request == null) {
                    onClose()
                } else {
                    busy = true
                    scope.launch {
                        actions.switchAccount(chat.ref, request, row.label)
                        onClose()
                    }
                }
            })
        }
    }
}

// Queued message

@Composable
fun EditQueuedSheet(session: ComputerSession, overlay: Overlay.EditQueued, onClose: () -> Unit) {
    val item = overlay.prompt
    val scope = rememberCoroutineScope()
    val actions = remember(session) { ChatActions(session) }
    var text by remember { mutableStateOf(item.text) }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val typed = text.trim()
    val canSave = !busy && typed != item.text && (typed.isNotEmpty() || item.attachmentCount > 0)
    Sheet("Edit Queued Message", onClose) {
        OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth(), readOnly = busy, minLines = 4, maxLines = 12, label = { Text("Message") })
        if (item.attachmentCount > 0) Muted(attachmentsLabel(item.attachmentCount))
        problem?.let { Banner(it) }
        FilledAction("Save", {
            busy = true
            scope.launch {
                problem = actions.editQueued(overlay.chat, item.id, item.text, typed)
                busy = false
                if (problem == null) onClose()
            }
        }, Modifier.fillMaxWidth(), enabled = canSave)
    }
}
