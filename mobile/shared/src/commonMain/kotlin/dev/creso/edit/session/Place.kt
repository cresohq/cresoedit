package dev.creso.edit.session

import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.FileMention
import dev.creso.edit.api.SkillMention
import dev.creso.edit.live.ChatRef
import dev.creso.edit.platform.KeyValueStore
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException

/** Where the user was on one computer, kept for when the system ends the app in the background. */
@Serializable
data class Place(
    val savedAt: Long,
    val workspace: String? = null,
    val tab: HomeTab = HomeTab.Chats,
    val chat: SavedChat? = null,
    val drafts: List<SavedChat> = emptyList(),
) {
    @Serializable
    data class SavedChat(
        val workspace: String,
        val chat: String,
        val draft: String = "",
        val files: List<FileMention> = emptyList(),
        val skills: List<SkillMention> = emptyList(),
    ) {
        val ref: ChatRef get() = ChatRef(workspace, chat)
    }

    /** Puts [session] back; the open chat only when the app was used a short while ago. */
    fun restoreInto(session: ComputerSession, now: Long) {
        session.restoreDrafts(drafts.associate { it.ref to Draft(it.draft, it.files, it.skills) })
        session.restorePlace(workspace, tab, chat?.ref?.takeIf { now - savedAt in 0..REOPEN_SECS })
    }

    companion object {
        private const val REOPEN_SECS = 30 * 60L

        fun of(session: ComputerSession, now: Long) = Place(
            savedAt = now,
            workspace = session.selectedWorkspace,
            tab = session.tab,
            chat = session.openChat?.ref?.let { SavedChat(it.workspaceId, it.chatId) },
            drafts = session.drafts.map { (ref, draft) ->
                SavedChat(ref.workspaceId, ref.chatId, draft.text, draft.files, draft.skills)
            },
        )

        fun load(store: KeyValueStore, computer: String): Place? = try {
            store.get(key(computer))?.let { CresoJson.decodeFromString(serializer(), it) }
        } catch (_: SerializationException) {
            null
        }

        fun save(store: KeyValueStore, computer: String, place: Place?) =
            store.set(key(computer), place?.let { CresoJson.encodeToString(serializer(), it) })

        private fun key(computer: String) = "place.$computer"
    }
}
