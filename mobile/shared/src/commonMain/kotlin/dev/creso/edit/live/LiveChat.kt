package dev.creso.edit.live

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

data class ChatRef(val workspaceId: String, val chatId: String)

/** Follows the open chat over the live connection. [send] sends one command. */
class LiveChat(private val send: suspend (JsonObject) -> Unit) {
    /** Whether the computer sends chat differences (older ones send every chat in full). */
    var supported: Boolean = false
    private var watch = 0L
    private var target: ChatRef? = null

    /** The chat exactly as the computer knows it, without local changes. */
    private var raw: JsonObject? = null

    /** Follows a chat from [raw] loaded with [base]; without a base the computer sends it all. */
    suspend fun follow(chat: ChatRef, raw: JsonObject? = null, base: String? = null) {
        if (!supported) return
        watch += 1
        target = chat
        this.raw = raw.takeIf { base != null }
        send(
            buildJsonObject {
                put("type", "watch_chat")
                put("watch", watch)
                put("workspace_id", chat.workspaceId)
                put("chat_id", chat.chatId)
                base?.let { put("base", it) }
            },
        )
    }

    suspend fun stop() {
        if (target == null) return
        target = null
        raw = null
        send(buildJsonObject { put("type", "unwatch_chat") })
    }

    /** Forgets the chat without telling the computer, because the connection is gone. */
    fun disconnected() {
        target = null
        raw = null
        supported = false
    }

    /**
     * Applies a `chat_delta` event while [open] is on screen. Returns the chat's new state, or
     * `null` when there is nothing to show: a late update of an earlier chat, or one that does
     * not fit (then the whole chat is requested).
     */
    suspend fun receive(event: JsonObject, open: ChatRef?): JsonObject? {
        val chat = target
        if (chat == null || event.long("watch") != watch) return null
        if (open != chat) {
            stop()
            return null
        }
        val next = try {
            applyPatch(raw, event["patch"] ?: throw PatchMismatchException("no patch")) as? JsonObject
                ?: throw PatchMismatchException("not a chat")
        } catch (_: PatchMismatchException) {
            follow(chat)
            return null
        }
        raw = next
        send(
            buildJsonObject {
                put("type", "confirm_chat")
                put("watch", watch)
                put("seq", event["seq"] ?: JsonPrimitive(0))
            },
        )
        return next
    }
}

internal fun JsonObject.long(key: String): Long? = primitive(this[key])?.toLongOrNull()

internal fun JsonObject.string(key: String): String? = primitive(this[key])

private fun primitive(value: JsonElement?): String? = (value as? JsonPrimitive)?.content
