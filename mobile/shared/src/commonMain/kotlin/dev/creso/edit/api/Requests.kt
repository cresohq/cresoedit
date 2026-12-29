package dev.creso.edit.api

import kotlinx.serialization.Serializable

@Serializable
data class PairRequest(val code: String, val deviceLabel: String? = null)

@Serializable
data class SendPromptRequest(
    val prompt: String,
    val images: List<InlineImage> = emptyList(),
    /** Makes a repeat of the same send a no-op on the computer. */
    val requestId: String,
)

@Serializable
data class EditPromptRequest(val originalText: String, val text: String)

@Serializable
data class SchedulePromptRequest(val text: String, val sendAtSecs: Long)

@Serializable
data class StopTaskRequest(val taskId: String)

@Serializable
data class PermissionAnswer(val requestId: String, val optionId: String)

/** [reason] says what should be different; only for a request that [ChatHead.rejectionReasonFor] names. */
@Serializable
data class PlanAnswer(val requestId: String, val accepted: Boolean, val reason: String? = null)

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

@Serializable
data class CreateChatRequest(
    val provider: String,
    val profileId: String? = null,
    val modelId: String? = null,
    val initialPrompt: String? = null,
    val thinking: Thinking? = null,
)
