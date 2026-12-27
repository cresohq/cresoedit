package dev.creso.edit.logic

import dev.creso.edit.api.ConfigOption
import dev.creso.edit.api.ModelInfo
import dev.creso.edit.api.ProfileOption
import dev.creso.edit.api.ProviderModels
import dev.creso.edit.api.ProviderOption
import dev.creso.edit.api.Thinking
import dev.creso.edit.api.ThinkingLevel
import kotlinx.serialization.Serializable

/** What the phone remembers about one provider. A `known` flag tells "Default" from "never set". */
@Serializable
data class RememberedChoice(
    val profileId: String? = null,
    val modelKnown: Boolean = false,
    val modelId: String? = null,
    val thinkingKnown: Boolean = false,
    val thinking: Thinking? = null,
)

/** The last choices for new chats in one project. */
@Serializable
data class NewChatChoice(
    val provider: String? = null,
    val byProvider: Map<String, RememberedChoice> = emptyMap(),
)

/**
 * How the New Chat sheet picks its starting values (`web/chat_choice.js`). A remembered value that
 * no longer exists falls back to the desktop's preferred one, then to the provider's default.
 */
object ChatChoice {
    /** The remembered provider when it is still installed, else the first installed one. */
    fun provider(installed: List<ProviderOption>, saved: NewChatChoice): ProviderOption? =
        installed.find { it.provider == saved.provider } ?: installed.firstOrNull()

    fun profile(profiles: List<ProfileOption>, remembered: RememberedChoice?): ProfileOption? =
        profiles.find { it.id == remembered?.profileId } ?: profiles.firstOrNull()

    /**
     * Model to preselect (`null` = the provider's default). [catalog] is `null` while the list is
     * not known: then only an explicit "Default" is taken from what was remembered.
     */
    fun model(catalog: ProviderModels?, remembered: RememberedChoice?, preferred: String?): String? {
        val models = catalog?.models?.takeIf { it.isNotEmpty() }
        fun listed(id: String) = models?.any { it.id == id } == true
        if (remembered?.modelKnown == true) {
            val model = remembered.modelId ?: return null
            if (listed(model)) return model
        }
        return preferred?.takeIf { models == null || listed(it) }
    }

    /** Thinking levels offered for [model] (`null` = the provider's default model). */
    fun levels(catalog: ProviderModels?, model: String?): List<ThinkingLevel> {
        if (catalog == null) return emptyList()
        return catalog.models.find { it.id == model }?.thinking ?: catalog.defaultThinking
    }

    /** The level with the same option and value, else the same value. */
    fun find(levels: List<ThinkingLevel>, thinking: Thinking?): ThinkingLevel? {
        if (thinking == null) return null
        return levels.find { it.option == thinking.option && it.value == thinking.value }
            ?: levels.find { it.value == thinking.value }
    }

    /** The level to preselect (`null` = "Default"): remembered, else the preferred one. */
    fun level(
        levels: List<ThinkingLevel>,
        remembered: RememberedChoice?,
        preferred: Thinking?,
    ): ThinkingLevel? {
        if (remembered?.thinkingKnown == true) {
            if (remembered.thinking == null) return null
            find(levels, remembered.thinking)?.let { return it }
        }
        return find(levels, preferred)
    }

    fun isThoughtOption(option: ConfigOption): Boolean =
        option.category in THOUGHT_CATEGORIES || option.id in THOUGHT_IDS

    fun isModelOption(option: ConfigOption): Boolean =
        option.id == "model" || option.category == "model"

    /** Whether a chat reported its own options: more than thinking levels and permissions. */
    fun reportsOptions(options: List<ConfigOption>, models: List<ModelInfo>): Boolean =
        models.isNotEmpty() || options.any { !isThoughtOption(it) && it.id != "creso_permission" }

    private val THOUGHT_CATEGORIES = setOf("thought_level", "thinking", "reasoning")
    private val THOUGHT_IDS = setOf("reasoning_effort", "thought_level", "thinking", "effort")
}
