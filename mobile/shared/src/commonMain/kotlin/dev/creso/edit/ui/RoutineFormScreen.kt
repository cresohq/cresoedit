package dev.creso.edit.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import dev.creso.edit.api.RoutineDetails
import dev.creso.edit.api.Thinking
import dev.creso.edit.api.ThinkingLevel
import dev.creso.edit.logic.RoutineDraft
import dev.creso.edit.session.RoutineForm

private const val FULL_AUTO_WARNING =
    "Routines run agents in full-auto mode: at the set times they run commands, edit files, and push branches " +
        "without asking you. Commands run with your permissions and can be dangerous. Only use routines on " +
        "repositories and prompts you trust.\n\nThis confirmation is remembered for this project (shared with " +
        "Creso Pilot). You can revoke it in Settings → Creso Pilot on the computer."

/**
 * Creates or edits a routine on the whole screen. Save and what went wrong stay above the fields,
 * so both are visible while the keyboard is open.
 */
@Composable
fun RoutineFormScreen(form: RoutineForm) {
    val navigator = LocalNavigator.current
    val draft = form.draft
    val details = form.details
    fun askFullAuto(agree: () -> Unit) =
        navigator.open(Overlay.Confirm("Agents run without asking", FULL_AUTO_WARNING, "I Understand", true, agree))
    fun leave() = leaveRoutineForm(form, navigator)
    BackHandler(onBack = ::leave)
    Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconAction(Icons.Close, "Close", ::leave)
            Text(
                if (form.routine == null) "New Routine" else "Edit Routine",
                Modifier.weight(1f).padding(horizontal = 4.dp).semantics { heading() },
                style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold,
            )
            if (draft != null) FilledAction(if (form.busy) "Saving…" else "Save", { form.save(::askFullAuto) }, enabled = !form.busy)
        }
        form.problem?.let { problem ->
            Column(
                Modifier.widthIn(max = FORM_WIDTH).padding(horizontal = 16.dp, vertical = 4.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Banner(problem)
                form.fix?.let { fix ->
                    QuietAction(fix.label, { form.apply(fix, ::askFullAuto) }, Modifier.fillMaxWidth(), enabled = !form.busy)
                }
                if (draft == null) FilledAction("Try Again", { form.load() }, Modifier.fillMaxWidth())
            }
        }
        if (draft == null || details == null) {
            if (form.problem == null) {
                Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator(color = Creso.colors.accent) }
            }
            return@Column
        }
        Column(
            Modifier.weight(1f).closesKeyboard().widthIn(max = FORM_WIDTH).verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            TextFields(draft, form.busy, form::edit)
            ScheduleFields(draft, details, form::edit)
            AgentFields(draft, form)
            RunFields(draft, form::edit)
        }
    }
}

/** Closes the form, then calls [then]. Asks first when that discards what was typed. */
internal fun leaveRoutineForm(form: RoutineForm, navigator: Navigator, then: () -> Unit = {}) {
    fun go() {
        form.close()
        then()
    }
    if (!form.isChanged) return go()
    navigator.open(Overlay.Confirm("Discard what you changed?", "The routine is not saved.", "Discard", true, ::go))
}

private val FORM_WIDTH = 560.dp

/** Changes the draft of the form. */
internal typealias EditRoutine = (RoutineDraft.() -> RoutineDraft) -> Unit

@Composable
private fun TextFields(draft: RoutineDraft, readOnly: Boolean, edit: EditRoutine) {
    val sentences = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences)
    OutlinedTextField(
        draft.name, { edit { copy(name = it) } }, Modifier.fillMaxWidth(),
        label = { Text("Name") }, placeholder = { Text("e.g. Triage new issues") }, singleLine = true, readOnly = readOnly,
        keyboardOptions = sentences,
    )
    OutlinedTextField(
        draft.prompt, { edit { copy(prompt = it) } }, Modifier.fillMaxWidth(),
        label = { Text("Prompt") }, placeholder = { Text("What the agent does on every run") },
        minLines = 4, maxLines = 12, readOnly = readOnly, keyboardOptions = sentences,
    )
}

@Composable
private fun AgentFields(draft: RoutineDraft, form: RoutineForm) {
    Select("Agent", form.providers.map { Choice(it.provider, it.displayName) }, draft.provider, { form.edit { pickProvider(it) } })
    Select(
        "Account", listOf(Choice<String?>(null, "Active account")) + form.accounts.map { Choice(it.id, it.label) },
        draft.profileId, { form.edit { copy(profileId = it) } },
    )
    Select(
        "Model", listOf(Choice<String?>(null, "Default model")) + form.models.map { Choice(it.id, it.label.ifEmpty { it.id }) },
        draft.model, form::pickModel, hint = "Loading models…".takeIf { form.loadingModels },
    )
    if (form.levels.isNotEmpty()) {
        Select(
            "Thinking level", listOf(Choice<ThinkingLevel?>(null, "Default")) + form.levels.map { Choice(it, it.label) },
            form.level, { level -> form.edit { copy(thinking = level?.let { Thinking(it.option, it.value) }) } },
        )
    }
}

@Composable
private fun RunFields(draft: RoutineDraft, edit: EditRoutine) {
    ChoiceRow("Works in", listOf(Choice("project", "Project folder"), Choice("worktree", "Own worktree")), { it == draft.folder }) {
        edit { copy(folder = it) }
    }
    Muted(
        if (draft.folder == "project") "The agent works in the project folder itself."
        else "Each run starts a fresh worktree from the latest base branch, like a Pilot issue. The previous run's " +
            "worktree is replaced; its commits stay on its branch.",
    )
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(role = Role.Switch) { edit { copy(catchUp = !catchUp) } },
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text("Catch up a missed run")
            Muted("On: when CresoEdit starts after missed times, the routine runs once. Off: missed times are skipped.")
        }
        Switch(draft.catchUp, onCheckedChange = null)
    }
}
