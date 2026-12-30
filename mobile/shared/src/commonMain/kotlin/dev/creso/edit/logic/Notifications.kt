package dev.creso.edit.logic

import dev.creso.edit.api.CresoJson
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException

/** What a notification is about: a chat of a paired computer, or Creso Pilot when [chat] is empty. */
data class NotificationTarget(val computer: String, val workspace: String, val chat: String, val isApproval: Boolean = false) {
    /** Whether both are about the same chat. */
    fun isAbout(other: NotificationTarget): Boolean =
        computer == other.computer && workspace == other.workspace && chat == other.chat
}

/** The kinds of notifications, each with a switch. The computer sends only those that are on. */
@Serializable
data class NotificationKinds(
    val approvals: Boolean = true,
    val errors: Boolean = true,
    val finished: Boolean = true,
    val pilot: Boolean = true,
)

/** What reads notifications while the app is closed. The iPhone extension reads the same JSON. */
@Serializable
data class NotificationKeys(
    /** Whether the lock screen may show what they say. */
    val showNames: Boolean = false,
    /** By the ID of the computer. */
    val computers: Map<String, NotificationKey> = emptyMap(),
) {
    fun toJson(): String = CresoJson.encodeToString(serializer(), this)

    override fun toString(): String = "NotificationKeys(hidden)"

    companion object {
        fun parse(json: String): NotificationKeys? = parse(serializer(), json)
    }
}

@Serializable
data class NotificationKey(
    /** 32 bytes as base64url, like the computer has them. */
    val key: String,
    /** Turned off, but the computer does not know yet: what it still sends is not shown. */
    val muted: Boolean = false,
) {
    override fun toString(): String = "NotificationKey(hidden, muted=$muted)"
}

/** What a computer sent, decrypted. */
@Serializable
data class NotificationMessage(
    @SerialName("v") val version: Int,
    val kind: String = "",
    val workspaceId: String = "",
    val chatId: String = "",
    /** A newer notification with the same one takes the place of this. */
    val tag: String = "",
    val title: String = "",
    val project: String = "",
    val text: String = "",
) {
    fun target(computer: String) = NotificationTarget(computer, workspaceId, chatId, isApproval = kind == "approval")

    companion object {
        /** The encryption covers this too, so nothing else can pass as a notification. */
        const val PURPOSE = "cresoedit push 1"

        /** Shown when a notification cannot be read, and on the lock screen. */
        const val NEWS = "CresoEdit has news."

        /** `null` for a format this app does not know. */
        fun parse(json: String): NotificationMessage? = parse(serializer(), json)?.takeIf { it.version == 1 }
    }
}

private fun <T> parse(serializer: KSerializer<T>, json: String): T? = try {
    CresoJson.decodeFromString(serializer, json)
} catch (_: SerializationException) {
    null
}
