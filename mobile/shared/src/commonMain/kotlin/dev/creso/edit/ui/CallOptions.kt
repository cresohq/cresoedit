package dev.creso.edit.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.CatalogModel
import dev.creso.edit.api.ProviderOption
import dev.creso.edit.call.CallChoice
import dev.creso.edit.session.ComputerSession

/** Whom the next call goes to, with which voice, and in which language. */
@Composable
fun CallOptionsSheet(session: ComputerSession, onClose: () -> Unit) {
    val app = LocalApp.current
    val computer = app.selected?.id ?: return
    var choice by remember { mutableStateOf(app.calls.choice(computer)) }
    fun change(next: CallChoice) {
        choice = next
        app.calls.choose(computer) { next.copy(voices = it.voices) }
    }
    Sheet("Live Options", onClose, subtitle = "Used from the next call on.".takeIf { app.calls.isRunning }) {
        // Every project offers the same agents.
        val providers = session.chats.values.firstOrNull { it.providers.isNotEmpty() }?.providers.orEmpty().filter { it.installed }
        Select(
            "Agent", listOf(Choice<String?>(null, "Automatic")) + providers.map { Choice(it.provider, it.displayName) },
            choice.provider, { change(choice.withProvider(it)) },
        )
        providers.find { it.provider == choice.provider }?.let { AgentOptions(session, it, choice, ::change) }
        Select(
            "Language", listOf(Choice<String?>(null, "Language of the phone")) + CallChoice.LANGUAGES.map { (tag, name) -> Choice(tag, name) },
            choice.language, { change(choice.copy(language = it)) }, hint = "You can say yes or no to a permission in German and English. The other languages need a tap.",
        )
        if (choice.voices.isNotEmpty()) {
            val voices = choice.voices.map { voice -> Choice<String?>(voice, voice.replaceFirstChar { it.uppercase() }) }
            Select("Voice", voices, choice.voice ?: choice.voices.first(), { change(choice.copy(voice = it)) })
        }
    }
}

@Composable
private fun AgentOptions(session: ComputerSession, provider: ProviderOption, choice: CallChoice, change: (CallChoice) -> Unit) {
    if (provider.profiles.size > 1) {
        val profiles = provider.profiles.map { Choice(it.id, it.label) }
        Select("Account", profiles, choice.profileId ?: profiles.first().value, { change(choice.copy(profileId = it)) })
    }
    var isLoading by remember(provider.provider) { mutableStateOf(true) }
    val models by produceState(emptyList<CatalogModel>(), provider.provider) {
        value = emptyList()
        val project = session.selectedWorkspace
        value = try {
            if (project == null) emptyList() else session.api.providerModels(project, provider.provider).models
        } catch (_: ApiException) {
            // The default still works.
            emptyList()
        }
        isLoading = false
    }
    val known = choice.model?.takeIf { id -> models.none { it.id == id } }?.let { CatalogModel(it, it) }
    Select(
        "Model", listOf(Choice<String?>(null, "Default")) + (listOfNotNull(known) + models).map { Choice(it.id, it.label.ifEmpty { it.id }) },
        choice.model, { change(choice.copy(model = it)) }, hint = if (isLoading) "Loading models…" else "A fast model answers sooner.",
    )
}
