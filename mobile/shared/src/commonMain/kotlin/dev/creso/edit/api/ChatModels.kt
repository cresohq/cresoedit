package dev.creso.edit.api

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
enum class RunState {
    @SerialName("idle") Idle,
    @SerialName("connecting") Connecting,
    @SerialName("working") Working,
    @SerialName("waiting_for_approval") WaitingForApproval,
    @SerialName("error") Error;

    /** Whether a turn runs (or waits in the middle of one), so it can be stopped. */
    val isBusy: Boolean get() = this == Working || this == Connecting || this == WaitingForApproval
}

@Serializable
data class BackgroundWakeup(val atSecs: Long = 0, val reason: String = "")

/** A row of a chat list. */
@Serializable
data class ChatSummary(
    val chatId: String,
    val workspaceId: String,
    val provider: String = "",
    val providerLabel: String = "",
    val profileLabel: String = "",
    val title: String = "",
    /** `null` from computers that cannot mark chats. */
    val marked: Boolean? = null,
    val selectedModel: String? = null,
    val runState: RunState = RunState.Idle,
    val hasPendingPermission: Boolean = false,
    val hasPendingPlan: Boolean = false,
    /** An agent proposed changes of CresoEdit's setup. */
    val hasPendingSetup: Boolean = false,
    val archived: Boolean = false,
    val messageCount: Int = 0,
    val updatedAtSecs: Long = 0,
    val lastError: String? = null,
    val backgroundTaskCount: Int = 0,
    val backgroundWakeup: BackgroundWakeup? = null,
    val usageLimitContinueAtSecs: Long? = null,
) {
    val needsApproval: Boolean get() = hasPendingPermission || hasPendingPlan || hasPendingSetup
}

@Serializable
data class InlineImage(val mimeType: String = "", val data: String = "")

@Serializable
data class ContextChip(
    val label: String = "",
    val path: String = "",
    val image: InlineImage? = null,
)

@Serializable
enum class ToolStatus { Pending, Running, Completed, Failed, Stopped, Skipped }

@Serializable
data class Subagent(
    val label: String = "",
    val task: String = "",
    val prompt: String? = null,
    val answer: String? = null,
    val state: ToolStatus? = null,
)

@Serializable
data class ToolCall(
    val callId: String = "",
    val name: String = "",
    val summary: String = "",
    val output: String? = null,
    val status: ToolStatus = ToolStatus.Pending,
    val touchedFiles: List<String> = emptyList(),
    val subagent: Subagent? = null,
    val parentCallId: String? = null,
)

@Serializable
enum class TodoStatus {
    @SerialName("pending") Pending,
    @SerialName("in_progress") InProgress,
    @SerialName("completed") Completed,
    @SerialName("cancelled") Cancelled,
}

@Serializable
data class PlanTodo(
    val id: String = "",
    val content: String = "",
    val status: TodoStatus = TodoStatus.Pending,
)

@Serializable
data class PlanPhase(val name: String = "", val todos: List<PlanTodo> = emptyList())

@Serializable
enum class PlanDecision {
    @SerialName("informational") Informational,
    @SerialName("pending") Pending,
    @SerialName("accepted") Accepted,
    @SerialName("rejected") Rejected,
    @SerialName("cancelled") Cancelled,
}

@Serializable
data class AgentPlan(
    val requestId: String = "",
    val name: String? = null,
    val overview: String? = null,
    val planMarkdown: String = "",
    val todos: List<PlanTodo> = emptyList(),
    val phases: List<PlanPhase> = emptyList(),
    val decision: PlanDecision = PlanDecision.Informational,
) {
    val hasDetails: Boolean
        get() = planMarkdown.isNotBlank() || !overview.isNullOrBlank() ||
            todos.isNotEmpty() || phases.isNotEmpty()
}

@Serializable
enum class MessageRole { System, User, Assistant }

@Serializable
data class ChatMessage(
    val id: Long = 0,
    val role: MessageRole = MessageRole.System,
    val text: String = "",
    val thinking: String = "",
    val toolCalls: List<ToolCall> = emptyList(),
    val contextChips: List<ContextChip> = emptyList(),
    val plan: AgentPlan? = null,
    val isStreaming: Boolean = false,
    val createdAtSecs: Long? = null,
    /** Who wrote a reply; absent in older chats. */
    val provider: String? = null,
    /**
     * Where the answer starts in the UTF-8 bytes of [text], after the notes between the tools. Only the last
     * reply of a turn that ended by itself has it.
     */
    val answerStart: Int? = null,
)

@Serializable
data class ModelInfo(val id: String, val displayName: String = "")

@Serializable
data class ConfigChoice(val value: String, val label: String = "")

@Serializable
data class ConfigOption(
    val id: String,
    val category: String? = null,
    val label: String = "",
    val currentValue: String = "",
    val choices: List<ConfigChoice> = emptyList(),
)

@Serializable
enum class PermissionKind { RejectOnce, RejectAlways, AllowOnce, AllowAlways }

@Serializable
data class PermissionOption(
    val optionId: String,
    val label: String = "",
    val kind: PermissionKind = PermissionKind.RejectOnce,
) {
    val allows: Boolean
        get() = kind == PermissionKind.AllowOnce || kind == PermissionKind.AllowAlways
}

@Serializable
data class PermissionRequest(
    val requestId: String,
    val title: String = "",
    val detail: String = "",
    val command: String? = null,
    val filePath: String? = null,
    val options: List<PermissionOption> = emptyList(),
) {
    /** What the agent wants to do, in one text. */
    val description: String
        get() = listOf(command, detail, filePath).firstOrNull { !it.isNullOrEmpty() }.orEmpty()
}

/** Changes of CresoEdit's setup that an agent proposes, as the dialog on the computer shows them. */
@Serializable
data class SetupProposal(
    val requestId: String,
    /** Why the agent wants the changes. */
    val reason: String? = null,
    val changes: List<SetupChange> = emptyList(),
)

@Serializable
data class SetupChange(
    /** What kind of thing changes, such as `Setting`. */
    val area: String = "",
    val title: String = "",
    /** The value now; `null` when the change adds something. */
    val old: String? = null,
    val new: String = "",
    val note: String? = null,
    /** Whether it is checked when the proposal opens. */
    val checked: Boolean = false,
    /** Can only be confirmed on the computer, such as a new MCP server. */
    val onComputer: Boolean = false,
)

@Serializable
data class QueuedPrompt(
    val id: Long,
    val text: String = "",
    val attachmentCount: Int = 0,
    val sending: Boolean = false,
)

@Serializable
data class ScheduledPrompt(
    val id: Long,
    val text: String = "",
    val attachmentCount: Int = 0,
    val sendAtSecs: Long = 0,
)

@Serializable
data class BackgroundTask(
    val id: String,
    val name: String = "",
    val description: String = "",
    val label: String = "",
    val canStop: Boolean = false,
)

@Serializable
data class AccountOption(val id: String, val label: String = "", val current: Boolean = false)

@Serializable
data class ApiKeyChoice(
    val usesApiKey: Boolean = false,
    val keyAvailable: Boolean = false,
    val keyLabel: String = "",
)

@Serializable
data class ProviderChoice(val provider: String, val label: String = "")

@Serializable
data class SwitchOptions(
    val accounts: List<AccountOption> = emptyList(),
    val apiKey: ApiKeyChoice? = null,
    val providers: List<ProviderChoice> = emptyList(),
    val canSwitch: Boolean = false,
)

@Serializable
data class UsageLimit(
    val label: String = "",
    val shortLabel: String = "",
    val usedPercent: Double = 0.0,
    val resetsAt: Long? = null,
)

/** Everything of a chat but its messages. */
@Serializable
data class ChatHead(
    val summary: ChatSummary,
    val models: List<ModelInfo> = emptyList(),
    val configOptions: List<ConfigOption> = emptyList(),
    val pendingPermission: PermissionRequest? = null,
    val pendingPlan: AgentPlan? = null,
    /** The open plan or permission that can be rejected with a reason. An older CresoEdit never names one. */
    val rejectionReasonFor: String? = null,
    val pendingSetup: SetupProposal? = null,
    /** The proposal that was answered last, here or anywhere else. */
    val setupAnswered: String? = null,
    val queueItems: List<QueuedPrompt> = emptyList(),
    val scheduledItems: List<ScheduledPrompt> = emptyList(),
    val connectingPromptId: Long? = null,
    val offersSteering: Boolean = false,
    val canSteer: Boolean = false,
    val backgroundTasks: List<BackgroundTask> = emptyList(),
    /** `null` until the agent reports it. */
    val supportsImages: Boolean? = null,
    val switch: SwitchOptions? = null,
    val usageLimits: List<UsageLimit> = emptyList(),
) {
    val needsApproval: Boolean get() = pendingPermission != null || pendingPlan != null || pendingSetup != null
}

/** An open chat. */
data class ChatDetail(val head: ChatHead, val messages: List<ChatMessage>) {
    val summary: ChatSummary get() = head.summary
}
