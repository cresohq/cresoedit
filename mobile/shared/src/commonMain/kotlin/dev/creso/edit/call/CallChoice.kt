package dev.creso.edit.call

import dev.creso.edit.api.CallCommand
import dev.creso.edit.api.CresoJson
import dev.creso.edit.live.ChatRef
import dev.creso.edit.platform.KeyValueStore
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException

/** How the user talks to one computer. Who answers is a setting of the computer. */
@Serializable
data class CallChoice(
    /** Language the user speaks, for example `de-DE`; `null` is that of the phone. */
    val language: String? = null,
) {
    fun start(callId: String?, chat: ChatRef, phoneLanguage: String) =
        CallCommand.Start(callId, chat.workspaceId, chat.chatId, language ?: phoneLanguage)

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
