package dev.creso.edit.api

import dev.creso.edit.logic.NotificationKinds
import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.EncodeDefault.Mode.NEVER
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable

@OptIn(ExperimentalSerializationApi::class)
@Serializable
data class PairRequest(
    val code: String,
    val deviceLabel: String? = null,
    /** Names this installation for good, so that a computer lists it once. */
    @EncodeDefault(NEVER) val clientId: String? = null,
    @EncodeDefault(NEVER) val kind: String? = null,
)

/** Asks a computer to let in [clientId], which is another computer. The user scanned a code [scannedAgoSecs] ago. */
@Serializable
data class TicketRequest(val clientId: String, val scannedAgoSecs: Long? = null)

/** Asks a computer to bring this phone to another one it knows. */
@Serializable
data class JoinRequest(val hostId: String)

@OptIn(ExperimentalSerializationApi::class)
@Serializable
data class SendPromptRequest(
    val prompt: String,
    val images: List<InlineImage> = emptyList(),
    /** Makes a repeat of the same send a no-op on the computer. */
    val requestId: String,
    @EncodeDefault(NEVER) val files: List<FileMention> = emptyList(),
    @EncodeDefault(NEVER) val skills: List<SkillMention> = emptyList(),
)

@Serializable
data class EditPromptRequest(val originalText: String, val text: String)

@OptIn(ExperimentalSerializationApi::class)
@Serializable
data class SchedulePromptRequest(
    val text: String,
    val sendAtSecs: Long,
    @EncodeDefault(NEVER) val files: List<FileMention> = emptyList(),
    @EncodeDefault(NEVER) val skills: List<SkillMention> = emptyList(),
)

@Serializable
data class StopTaskRequest(val taskId: String)

@Serializable
data class PermissionAnswer(val requestId: String, val optionId: String)

/** [reason] says what should be different; only for a request that [ChatHead.rejectionReasonFor] names. */
@Serializable
data class PlanAnswer(val requestId: String, val accepted: Boolean, val reason: String? = null)

/** [checked] are the positions of the changes to apply. Their values stay on the computer. */
@Serializable
data class SetupAnswer(val requestId: String, val accepted: Boolean, val checked: List<Int> = emptyList())

@Serializable
data class SetOptionRequest(val optionId: String, val value: String)

/** Exactly one of the two fields is set. */
@Serializable
data class SwitchAccountRequest(val profileId: String? = null, val useApiKey: Boolean? = null)

@Serializable
data class SwitchProviderRequest(val provider: String)

@Serializable
data class MarkRequest(val marked: Boolean)

@Serializable
data class RenameChatRequest(val title: String)

/** Where and how to send notifications to this phone. */
@Serializable
data class NotificationRequest(val system: String, val address: String, val key: String, val kinds: NotificationKinds) {
    override fun toString(): String = "NotificationRequest($system, hidden, $kinds)"
}

@Serializable
data class CreateChatRequest(
    val provider: String,
    val profileId: String? = null,
    val modelId: String? = null,
    val initialPrompt: String? = null,
    val thinking: Thinking? = null,
)
