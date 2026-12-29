package dev.creso.edit.live

import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.GitOverview
import dev.creso.edit.api.HostTheme
import dev.creso.edit.api.PilotStatus
import dev.creso.edit.api.ProviderOption
import dev.creso.edit.api.Routine
import dev.creso.edit.api.Workspace
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

/** An event of the live connection (`ServerEvent` in `crates/creso-remote/src/protocol.rs`). */
sealed interface LiveEvent {
    /** Sent on connect and after this app fell behind: everything has to be loaded again. */
    @Serializable
    data class Resync(val workspaces: List<Workspace> = emptyList(), val chatDeltas: Boolean = false) : LiveEvent

    @Serializable
    data class Workspaces(val workspaces: List<Workspace> = emptyList()) : LiveEvent

    /** `null` lists did not change. */
    @Serializable
    data class Chats(
        @SerialName("workspace_id") val workspace: String,
        val active: List<ChatSummary> = emptyList(),
        val archived: List<ChatSummary>? = null,
        val providers: List<ProviderOption>? = null,
    ) : LiveEvent

    /** What changed in the open chat; see [LiveChat.receive]. */
    data class ChatDelta(val raw: JsonObject) : LiveEvent

    /** A whole chat, from computers that do not send differences. */
    data class Chat(val ref: ChatRef, val raw: JsonObject) : LiveEvent

    @Serializable
    data class Git(@SerialName("workspace_id") val workspace: String, val git: GitOverview) : LiveEvent

    /** `null`: Routines were turned off. */
    @Serializable
    data class Routines(
        @SerialName("workspace_id") val workspace: String,
        val routines: List<Routine>? = null,
    ) : LiveEvent

    @Serializable
    data class Pilot(@SerialName("workspace_id") val workspace: String, val pilot: PilotStatus) : LiveEvent

    @Serializable
    data class HostSettings(
        val allowApprovals: Boolean = false,
        val plannedMessages: Boolean = false,
        val readAloud: Boolean = false,
        val fileMentions: Boolean = false,
    ) : LiveEvent

    @Serializable
    data class Theme(val theme: HostTheme) : LiveEvent

    /** A chat needs an approval, finished its turn, or failed; or the Pilot has news. */
    @Serializable
    data class Hint(
        val workspaceId: String,
        val workspaceName: String = "",
        val chatId: String = "",
        val chatTitle: String = "",
        val kind: String = "",
        val message: String = "",
    ) : LiveEvent {
        val ref: ChatRef get() = ChatRef(workspaceId, chatId)
        val text: String get() = "$workspaceName · $chatTitle: $message"
    }

    @Serializable
    data class CommandError(val message: String = "The computer could not do that.") : LiveEvent

    companion object {
        /**
         * Reads one event; `null` for one this app does not know.
         *
         * @throws kotlinx.serialization.SerializationException when it is no event at all.
         */
        fun parse(text: String): LiveEvent? {
            val event = CresoJson.parseToJsonElement(text) as? JsonObject ?: return null
            return when (event.string("type")) {
                "resync" -> read(Resync.serializer(), event)
                "workspaces_updated" -> read(Workspaces.serializer(), event)
                "workspace_chats_changed" -> read(Chats.serializer(), event)
                "chat_delta" -> ChatDelta(event)
                "chat_updated" -> wholeChat(event)
                "git_updated" -> read(Git.serializer(), event)
                "routines_updated" -> read(Routines.serializer(), event)
                "pilot_updated" -> read(Pilot.serializer(), event)
                "host_settings_updated" -> read(HostSettings.serializer(), event)
                "host_theme_updated" -> read(Theme.serializer(), event)
                "notification_hint" -> read(Hint.serializer(), event)
                "command_error" -> read(CommandError.serializer(), event)
                else -> null
            }
        }

        private fun wholeChat(event: JsonObject): LiveEvent? {
            val chat = event["chat"] as? JsonObject ?: return null
            val id = (chat["summary"] as? JsonObject)?.string("chat_id") ?: return null
            return Chat(ChatRef(event.string("workspace_id") ?: return null, id), chat)
        }

        private fun read(serializer: DeserializationStrategy<LiveEvent>, event: JsonObject): LiveEvent =
            CresoJson.decodeFromJsonElement(serializer, event)
    }
}
