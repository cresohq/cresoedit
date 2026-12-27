package dev.creso.edit.live

import dev.creso.edit.api.ChatDetail
import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.CresoJson
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject

/** A chat as the computer sent it, and what the app shows of it. */
class DecodedChat(val raw: JsonObject, val detail: ChatDetail)

private const val MESSAGES = "messages"

/**
 * Decodes the open chat after an update, but only what changed since [previous]: an unchanged
 * message stays the same [ChatMessage] object, so only the row of a changed one is drawn again.
 *
 * @throws kotlinx.serialization.SerializationException for a chat this app cannot read.
 */
fun decodeChat(next: JsonObject, previous: DecodedChat?): DecodedChat {
    val old = previous?.detail
    val head = old?.head?.takeIf { sameHead(previous.raw, next) }
        ?: CresoJson.decodeFromJsonElement(ChatHead.serializer(), JsonObject(next - MESSAGES))
            .let { if (it == old?.head) old.head else it }
    val messages = decodeMessages(messages(previous?.raw), old?.messages.orEmpty(), messages(next))
    return DecodedChat(next, ChatDetail(head, messages))
}

private fun decodeMessages(
    oldRaw: List<JsonElement>,
    old: List<ChatMessage>,
    next: List<JsonElement>,
): List<ChatMessage> {
    if (oldRaw === next) return old
    return next.mapIndexed { index, message ->
        val before = old.getOrNull(index)
        if (before != null && oldRaw.getOrNull(index) === message) return@mapIndexed before
        val decoded = CresoJson.decodeFromJsonElement(ChatMessage.serializer(), message)
        if (decoded == before) before else decoded
    }
}

private fun sameHead(old: JsonObject, next: JsonObject): Boolean =
    old.size == next.size && next.all { (key, value) -> key == MESSAGES || old[key] === value }

private fun messages(chat: JsonObject?): List<JsonElement> = chat?.get(MESSAGES) as? JsonArray ?: emptyList()
