package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.CatalogModel
import dev.creso.edit.api.ProfileOption
import dev.creso.edit.api.ProviderModels
import dev.creso.edit.api.ProviderOption
import dev.creso.edit.api.RoutineDetails
import dev.creso.edit.api.RoutineFields
import dev.creso.edit.api.Thinking
import dev.creso.edit.api.ThinkingLevel
import dev.creso.edit.logic.ChatChoice
import dev.creso.edit.logic.InvalidRoutine
import dev.creso.edit.logic.RoutineDraft
import dev.creso.edit.logic.SendGuard
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** A way out when the routine changed elsewhere while the form was open. */
enum class RoutineFix(val label: String) { Replace("Replace It with Mine"), SaveAsNew("Save as a New Routine") }

/**
 * The form that creates or edits a routine. What was typed stays until it is saved or discarded:
 * a refused or unanswered save only sets [problem].
 */
class RoutineForm(private val session: ComputerSession, val workspace: String, routine: String?) {
    private val api = session.api

    /** The routine to change; `null` creates one. */
    var routine by mutableStateOf(routine)
        private set

    /** What the computer sent; `null` until it answered. */
    var details by mutableStateOf<RoutineDetails?>(null)
        private set
    private var start: RoutineDraft? = null
    var draft by mutableStateOf<RoutineDraft?>(null)
        private set
    var problem by mutableStateOf<String?>(null)
        private set
    var fix by mutableStateOf<RoutineFix?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    private var version: String? = null
    private var confirmed = false

    /**
     * The user agreed in this form. Only that is sent as a confirmation: when the project's was
     * revoked since, the computer asks again.
     */
    private var agreed = false
    private var loading = false

    /** The same for every attempt to save this new routine, so it is never created twice. */
    private var requestId = SendGuard.newRequestId()

    private var catalog by mutableStateOf<ProviderModels?>(null)
    private var catalogOf by mutableStateOf<String?>(null)

    val isChanged: Boolean get() = draft != start

    init {
        load()
    }

    fun load(): Job = session.env.scope.launch {
        if (loading) return@launch
        loading = true
        problem = null
        try {
            val id = routine
            val loaded = if (id == null) api.newRoutine(workspace) else api.routine(workspace, id)
            val shown = RoutineDraft.of(loaded)
            details = loaded
            version = loaded.version
            confirmed = loaded.fullAutoConfirmed
            start = shown
            draft = shown
            loadModels()
        } catch (error: ApiException) {
            refused(error)
            fix = null
        } catch (_: IllegalArgumentException) {
            problem = "This routine cannot be shown. Update the app."
        } finally {
            loading = false
        }
    }

    /** Changes the draft, but not while it is being saved: the change would be lost. */
    fun edit(change: RoutineDraft.() -> RoutineDraft) {
        if (busy) return
        val before = draft ?: return
        val next = before.change()
        draft = next
        // What was wrong may be right now; a change made elsewhere still has to be decided.
        if (fix == null) problem = null
        if (next.provider != before.provider) session.env.scope.launch { loadModels() }
    }

    fun close() {
        if (session.routineForm === this) session.routineForm = null
    }

    // The agent

    /** Installed agents, and the routine's own when it is not among them. */
    val providers: List<ProviderOption>
        get() {
            val known = session.chats[workspace]?.providers.orEmpty()
            val id = draft?.provider
            val current = known.find { it.provider == id } ?: id?.let { ProviderOption(it, it) }
            val usable = known.filter { it.installed }
            if (current == null || current in usable) return usable
            return listOf(current.copy(displayName = "${current.displayName} (not available)")) + usable
        }

    /** Accounts next to the active one. */
    val accounts: List<ProfileOption>
        get() {
            val known = providers.find { it.provider == draft?.provider }?.profiles.orEmpty().filter { it.id != null }
            val chosen = draft?.profileId
            return if (chosen == null || known.any { it.id == chosen }) known else known + ProfileOption(chosen, "Removed account")
        }

    val loadingModels: Boolean get() = catalogOf != draft?.provider

    /** A saved model stays selectable even when the agent does not report it. */
    val models: List<CatalogModel>
        get() {
            val known = catalog?.models.orEmpty()
            val chosen = draft?.model
            return if (chosen == null || known.any { it.id == chosen }) known else known + CatalogModel(chosen, chosen)
        }

    val levels: List<ThinkingLevel>
        get() {
            val known = ChatChoice.levels(catalog, draft?.model)
            val chosen = draft?.thinking
            if (chosen == null || ChatChoice.find(known, chosen) != null) return known
            return known + ThinkingLevel(chosen.option, chosen.value, chosen.value)
        }

    val level: ThinkingLevel? get() = ChatChoice.find(levels, draft?.thinking)

    /** Keeps the thinking level when the new model has it too. */
    fun pickModel(id: String?) = edit {
        val kept = ChatChoice.find(ChatChoice.levels(catalog, id), thinking)
        copy(model = id, thinking = kept?.let { Thinking(it.option, it.value) })
    }

    /** Without an answer the default model stays usable. */
    private suspend fun loadModels() {
        val asked = draft?.provider ?: return
        catalog = null
        catalogOf = null
        val loaded = try {
            api.providerModels(workspace, asked)
        } catch (_: ApiException) {
            null
        }
        if (draft?.provider != asked) return
        catalog = loaded
        catalogOf = asked
    }

    // Saving

    /** Saves the routine. [askFullAuto] shows that agents run without asking, then calls its argument. */
    fun save(askFullAuto: (agree: () -> Unit) -> Unit) {
        if (busy) return
        val fields = try {
            draft?.fields() ?: return
        } catch (invalid: InvalidRoutine) {
            problem = invalid.message
            fix = null
            return
        }
        if (routine == null && !confirmed && !agreed) {
            askFullAuto {
                agreed = true
                save(askFullAuto)
            }
            return
        }
        busy = true
        problem = null
        fix = null
        session.env.scope.launch {
            try {
                SendGuard.sendWithRetry { send(fields) }
                busy = false
                session.env.toasts.show("Routine saved", ToastKind.Success)
                close()
                session.reloadUnlessLive(workspace)
            } catch (error: ApiException) {
                busy = false
                if (error.code == "confirm_full_auto") {
                    confirmed = false
                    agreed = false
                    save(askFullAuto)
                } else {
                    refused(error)
                }
            }
        }
    }

    private suspend fun send(fields: RoutineFields) {
        val id = routine
        if (id == null) {
            api.createRoutine(workspace, requestId, agreed, fields)
        } else {
            api.editRoutine(workspace, id, version.orEmpty(), fields)
        }
    }

    private fun refused(error: ApiException) {
        val typedStays = "${error.message} What you typed is still here."
        when {
            error.status == 401 -> session.markRevoked()
            error.code == "changed" && routine != null -> {
                problem = typedStays
                fix = RoutineFix.Replace
            }
            error.code == "changed" || error.code == "gone" -> {
                problem = typedStays
                fix = RoutineFix.SaveAsNew
            }
            else -> problem = routineProblem(error)
        }
    }

    fun apply(fix: RoutineFix, askFullAuto: (agree: () -> Unit) -> Unit) {
        if (busy) return
        if (fix == RoutineFix.SaveAsNew) {
            routine = null
            version = null
            requestId = SendGuard.newRequestId()
            return save(askFullAuto)
        }
        val id = routine ?: return
        busy = true
        session.env.scope.launch {
            try {
                version = api.routine(workspace, id).version
                busy = false
                save(askFullAuto)
            } catch (error: ApiException) {
                busy = false
                refused(error)
            }
        }
    }
}

const val ROUTINES_NEED_APPROVALS =
    "Allow remote approvals is off in CresoEdit (Settings → Remote). Routines run agents without asking, " +
        "so from here you can only pause, stop, and delete them."

/** Why a request about a routine failed, for the user. */
internal fun routineProblem(error: ApiException): String = when {
    error.status == 403 -> ROUTINES_NEED_APPROVALS
    error.isUnanswered -> "No answer from CresoEdit. Check the connection and try again."
    else -> error.message.orEmpty()
}
