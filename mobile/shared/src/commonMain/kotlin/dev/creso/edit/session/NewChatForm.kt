package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.CatalogModel
import dev.creso.edit.api.CompanionApi
import dev.creso.edit.api.CreateChatRequest
import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.ProfileOption
import dev.creso.edit.api.ProviderModels
import dev.creso.edit.api.ProviderOption
import dev.creso.edit.api.ThinkingLevel
import dev.creso.edit.api.Thinking
import dev.creso.edit.logic.ChatChoice
import dev.creso.edit.logic.NewChatChoice
import dev.creso.edit.logic.RememberedChoice
import dev.creso.edit.platform.KeyValueStore
import kotlinx.serialization.SerializationException

/** The New Chat sheet: starts with the last choices of the project and remembers the new ones. */
class NewChatForm(
    private val workspace: String,
    providers: List<ProviderOption>,
    private val api: CompanionApi,
    private val store: KeyValueStore,
) {
    val providers: List<ProviderOption> = providers.filter { it.installed }
    private var saved: NewChatChoice = load()

    var provider by mutableStateOf(ChatChoice.provider(this.providers, saved))
        private set
    var profile by mutableStateOf<ProfileOption?>(null)

    /** `null` is the provider's default. */
    var model by mutableStateOf<String?>(null)
        private set
    var level by mutableStateOf<ThinkingLevel?>(null)
        private set
    var loading by mutableStateOf(false)
        private set
    private var catalog by mutableStateOf<ProviderModels?>(null)

    /** Whether the user picked a model or level, which then outranks what was remembered. */
    private var touched = false
    var message by mutableStateOf("")

    init {
        startProvider()
    }

    val profiles: List<ProfileOption> get() = provider?.profiles.orEmpty().ifEmpty { listOf(ProfileOption(null, "Default")) }

    /** Models to pick from; only the preferred one while the list is not known. */
    val models: List<CatalogModel>
        get() = catalog?.models?.takeIf { it.isNotEmpty() }
            ?: listOfNotNull(preferredModel?.let { CatalogModel(it, it) })

    /** "Default" starts the preferred model, so its levels are the ones offered. */
    val levels: List<ThinkingLevel> get() = ChatChoice.levels(catalog, model ?: catalog?.preferredModel)

    private val preferredModel: String?
        get() = if (catalog != null) catalog?.preferredModel else provider?.defaultModel

    private val remembered: RememberedChoice? get() = saved.byProvider[provider?.provider]

    fun pickProvider(next: ProviderOption) {
        provider = next
        startProvider()
    }

    fun pickModel(id: String?) {
        touched = true
        model = id
        level = ChatChoice.level(levels, current(), catalog?.preferredThinking)
    }

    fun pickLevel(next: ThinkingLevel?) {
        touched = true
        level = next
    }

    private fun startProvider() {
        catalog = null
        touched = false
        profile = ChatChoice.profile(profiles, remembered)
        preselect(remembered)
    }

    private fun preselect(wanted: RememberedChoice?) {
        model = ChatChoice.model(catalog, wanted, preferredModel)
        level = ChatChoice.level(levels, wanted, catalog?.preferredThinking)
    }

    /** What the sheet shows now, in the shape that is remembered. */
    private fun current() = RememberedChoice(
        modelKnown = true,
        modelId = model,
        thinkingKnown = true,
        thinking = level?.let { Thinking(it.option, it.value) },
    )

    /** Loads the models of the picked provider. Without an answer its default stays usable. */
    suspend fun loadModels() {
        val asked = provider?.provider ?: return
        loading = true
        try {
            val loaded = api.providerModels(workspace, asked)
            if (provider?.provider != asked) return
            catalog = loaded
            preselect(if (touched) current() else remembered)
        } catch (_: ApiException) {
            // The sheet keeps working with the provider's default.
        } finally {
            if (provider?.provider == asked) loading = false
        }
    }

    fun request(): CreateChatRequest? {
        val chosen = provider ?: return null
        return CreateChatRequest(
            provider = chosen.provider,
            profileId = profile?.id,
            modelId = model,
            initialPrompt = message.trim().ifEmpty { null },
            thinking = level?.let { Thinking(it.option, it.value) },
        )
    }

    /** Remembers only what could be picked: an unknown list keeps the earlier model and level. */
    fun remember() {
        val chosen = provider?.provider ?: return
        val before = remembered ?: RememberedChoice()
        val now = current()
        val knowsModels = catalog?.models?.isNotEmpty() == true || touched
        val knowsLevels = levels.isNotEmpty()
        val choice = RememberedChoice(
            profileId = profile?.id,
            modelKnown = knowsModels || before.modelKnown,
            modelId = if (knowsModels) now.modelId else before.modelId,
            thinkingKnown = knowsLevels || before.thinkingKnown,
            thinking = if (knowsLevels) now.thinking else before.thinking,
        )
        saved = NewChatChoice(chosen, saved.byProvider + (chosen to choice))
        store.set(key, CresoJson.encodeToString(NewChatChoice.serializer(), saved))
    }

    private val key get() = "new_chat.$workspace"

    private fun load(): NewChatChoice = try {
        store.get(key)?.let { CresoJson.decodeFromString(NewChatChoice.serializer(), it) }
    } catch (_: SerializationException) {
        null
    } ?: NewChatChoice()
}
