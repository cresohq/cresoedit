package dev.creso.edit.call

import dev.creso.edit.api.CallCommand
import dev.creso.edit.api.CresoJson
import dev.creso.edit.platform.KeyValueStore
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException

/** Whom the user talks to and how, for one computer. What is `null` is left to the computer or the phone. */
@Serializable
data class CallChoice(
    val provider: String? = null,
    val profileId: String? = null,
    val model: String? = null,
    val voice: String? = null,
    /** Language the user speaks, for example `de-DE`. */
    val language: String? = null,
    /** Voices the computer offered in the last call. */
    val voices: List<String> = emptyList(),
) {
    /** Another agent has other accounts and models. */
    fun withProvider(next: String?): CallChoice = copy(provider = next, profileId = null, model = null)

    fun start(callId: String?, phoneLanguage: String, conversationId: String? = null) =
        CallCommand.Start(callId, provider, profileId, model, voice, language ?: phoneLanguage, conversationId)

    companion object {
        /** The languages the voice speaks. */
        val LANGUAGES = listOf(
            "de-DE" to "German", "en-US" to "English", "fr-FR" to "French", "es-ES" to "Spanish", "it-IT" to "Italian",
            "pt-BR" to "Portuguese", "ru-RU" to "Russian", "zh-CN" to "Chinese", "ja-JP" to "Japanese", "ko-KR" to "Korean",
        )

        fun load(store: KeyValueStore, computer: String): CallChoice = try {
            store.get(key(computer))?.let { CresoJson.decodeFromString(serializer(), it) }
        } catch (_: SerializationException) {
            null
        } ?: CallChoice()

        /** Remembers [choice], or forgets it for `null`. */
        fun save(store: KeyValueStore, computer: String, choice: CallChoice?) =
            store.set(key(computer), choice?.let { CresoJson.encodeToString(serializer(), it) })

        private fun key(computer: String) = "call.$computer"
    }
}
