package dev.creso.edit.api

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class Workspace(
    val id: String,
    val name: String = "",
    val path: String = "",
    val workingCount: Int = 0,
    val approvalCount: Int = 0,
    val gitDirtyCount: Int = 0,
    val windowOpen: Boolean = false,
    /** Chats that wait only for an answer to setup changes; [approvalCount] leaves them out. */
    val setupCount: Int = 0,
) {
    /** Chats that wait for an answer of the user. */
    val waitingCount: Int get() = approvalCount + setupCount
}

@Serializable
data class WorkspacesResponse(val workspaces: List<Workspace> = emptyList())

@Serializable
data class ProfileOption(val id: String? = null, val label: String = "")

@Serializable
data class ProviderOption(
    val provider: String,
    val displayName: String = "",
    val installed: Boolean = false,
    val profiles: List<ProfileOption> = emptyList(),
    val defaultModel: String? = null,
)

@Serializable
data class WorkspaceChats(
    val active: List<ChatSummary> = emptyList(),
    val archived: List<ChatSummary> = emptyList(),
    val providers: List<ProviderOption> = emptyList(),
    val pilot: PilotStatus? = null,
)

@Serializable
data class GitFile(
    val path: String = "",
    val originalPath: String? = null,
    val badge: String = "",
)

@Serializable
data class GitOverview(
    val isRepo: Boolean = false,
    val branch: String = "",
    val detached: Boolean = false,
    val upstream: String? = null,
    val ahead: Int = 0,
    val behind: Int = 0,
    val inMerge: Boolean = false,
    val inRebase: Boolean = false,
    val staged: List<GitFile> = emptyList(),
    val unstaged: List<GitFile> = emptyList(),
    val untracked: List<GitFile> = emptyList(),
    val conflicted: List<GitFile> = emptyList(),
)

@Serializable
enum class PilotState {
    @SerialName("idle") Idle,
    @SerialName("running") Running,
    @SerialName("paused") Paused,
    @SerialName("waiting") Waiting,
}

@Serializable
data class PilotRun(
    val number: Long = 0,
    val title: String = "",
    val url: String = "",
    val phase: String = "",
    val step: String = "",
    val slot: Int = 0,
    val retryAt: Long? = null,
    val provider: String? = null,
    val startedAt: Long = 0,
    val chatId: String? = null,
)

@Serializable
data class PilotQueueItem(
    val number: Long = 0,
    val title: String = "",
    val waitingOn: List<Long> = emptyList(),
    val needs: String? = null,
)

@Serializable
data class PilotResult(
    val number: Long = 0,
    val title: String = "",
    /** `merged`, `pr_open`, `blocked`, or `failed`. */
    val kind: String = "",
    val label: String = "",
    val url: String? = null,
    val detail: String = "",
    val provider: String? = null,
)

@Serializable
data class ManualTest(val heading: String = "", val tested: Boolean = false, val body: String = "")

@Serializable
data class PilotStatus(
    val state: PilotState = PilotState.Idle,
    val stateLabel: String = "",
    val current: PilotRun? = null,
    val runs: List<PilotRun> = emptyList(),
    val retryAt: Long? = null,
    val queue: List<PilotQueueItem> = emptyList(),
    val results: List<PilotResult> = emptyList(),
    val manualTests: List<ManualTest> = emptyList(),
    val canStart: Boolean = false,
    val startBlocker: String? = null,
    val queueLoading: Boolean = false,
    val queueLoadedAt: Long? = null,
    val error: String? = null,
) {
    /** Every running issue; computers from before parallel runs only send `current`. */
    val allRuns: List<PilotRun> get() = runs.ifEmpty { listOfNotNull(current) }

    /** Untested manual tests, shown as the badge of the Pilot tab. */
    val openTests: Int get() = manualTests.count { !it.tested }
}

@Serializable
data class RoutineRun(
    /** `running`, `done`, `failed`, `skipped`, or `stopped`. */
    val result: String = "",
    val label: String = "",
    val startedAt: Long = 0,
    val detail: String = "",
    val chatId: String? = null,
    val provider: String? = null,
    val scheduled: Boolean = true,
)

@Serializable
data class Routine(
    val id: String,
    val name: String = "",
    val schedule: String = "",
    val nextRunAt: Long? = null,
    val paused: Boolean = false,
    val lastRun: RoutineRun? = null,
    val chatIds: List<String> = emptyList(),
)

@Serializable
data class RoutinesResponse(val routines: List<Routine> = emptyList())

@Serializable
data class AccountUsage(
    val provider: String = "",
    val providerLabel: String = "",
    val accountLabel: String = "",
    val planLabel: String? = null,
    val limits: List<UsageLimit> = emptyList(),
    val ageSecs: Long? = null,
    val refreshing: Boolean = false,
    val problem: String? = null,
)

@Serializable
data class AccountUsageResponse(val accounts: List<AccountUsage> = emptyList())

@Serializable
data class ThinkingLevel(val option: String, val value: String, val label: String = "")

@Serializable
data class CatalogModel(
    val id: String,
    val label: String = "",
    val thinking: List<ThinkingLevel> = emptyList(),
)

/** Models and thinking levels a provider offers. */
@Serializable
data class ProviderModels(
    val models: List<CatalogModel> = emptyList(),
    val defaultThinking: List<ThinkingLevel> = emptyList(),
    val preferredModel: String? = null,
    val preferredThinking: Thinking? = null,
    val error: String? = null,
)

/** A thinking level by its option and value. */
@Serializable
data class Thinking(val option: String, val value: String)

/** Colors of a desktop theme as `#RRGGBB` or `#RRGGBBAA`. */
@Serializable
data class HostTheme(
    val id: String = "",
    val name: String = "",
    val dark: Boolean = true,
    val background: String = "",
    val surface: String = "",
    val surfaceElevated: String = "",
    val surfaceHover: String = "",
    val border: String = "",
    val text: String = "",
    val textMuted: String = "",
    val accent: String = "",
    val accentText: String = "",
    val ok: String = "",
    val warn: String = "",
    val danger: String = "",
)

@Serializable
data class ThemeList(val themes: List<HostTheme> = emptyList())

@Serializable
data class Me(
    val apiVersion: Int = 1,
    val deviceId: String = "",
    val deviceLabel: String = "",
    val allowApprovals: Boolean = true,
    val plannedMessages: Boolean = false,
    val hostName: String = "",
    val hostTheme: HostTheme? = null,
    val accountUsage: Boolean = false,
    /** Whether routines can be created, changed, and run from here; older computers only list them. */
    val manageRoutines: Boolean = false,
    /** Longest title of a chat in Unicode characters; `null` from computers that cannot rename chats. */
    val maxChatTitleChars: Int? = null,
    /** Whether the computer takes Live calls with a chat; it may still lack a voice. */
    val chatLive: Boolean = false,
    /** Live as it was up to CresoEdit 4.6, in conversations of its own, which this app no longer has. */
    val live: Boolean = false,
    /** Whether the computer reads replies aloud when asked to. */
    val readAloud: Boolean = false,
    /** Whether the computer writes down dictated messages; it may still lack a Whisper model. */
    val dictation: Boolean = false,
    /** Longest recording it writes down at once; `null` from computers that take a good five minutes. */
    val dictationSeconds: Int? = null,
    /** Whether the computer searches its chats. */
    val chatSearch: Boolean = false,
    /** Whether the computer lists the commands and skills for `/`. */
    val promptCommands: Boolean = false,
    /** Whether the computer finds files for `@`; it has a setting for it. */
    val fileMentions: Boolean = false,
    /** Name of the computer's time zone, for example `Europe/Berlin`. */
    val timeZone: String? = null,
    /** How far its clock is ahead of UTC now, for when [timeZone] is missing or unknown here. */
    val utcOffsetSecs: Int? = null,
    /** `null` from computers that send no notifications while the app is closed. */
    val notifications: NotificationState? = null,
    /** Names the computer for good; two may have the same name. `null` from older ones. */
    val hostId: String? = null,
    /** `null` unless this phone may connect other devices with the computer. */
    val connect: ConnectState? = null,
)

/** The computers that one knows and can bring this phone to. */
@Serializable
data class ConnectState(val computers: List<KnownComputer> = emptyList())

@Serializable
data class KnownComputer(val hostId: String, val name: String = "")

/** A one-time ticket for one other device, in place of a code. */
@Serializable
data class Ticket(
    val ticket: String,
    val hostId: String,
    val hostName: String = "",
    val address: String? = null,
    /** The same ticket for Smart Connect, which works from any network. */
    val invitation: String? = null,
) {
    override fun toString(): String = "Ticket(hostId=$hostId, ticket=hidden)"
}

/** A computer that lets another device in, with the ticket for it. */
@Serializable
data class ComputerOffer(
    val hostId: String,
    val name: String,
    val addresses: List<String>,
    val ticket: String,
    val invitation: String? = null,
    /** How long ago the user scanned the code that led to this: what was removed before comes back. */
    val scannedAgoSecs: Long? = null,
) {
    override fun toString(): String = "ComputerOffer(hostId=$hostId, ticket=hidden)"
}

/** Whether the computers are connected already; otherwise the one that was asked tries again by itself. */
@Serializable
data class OfferAnswer(val connected: Boolean = false)

/** Whether the computer has an address of this phone; it drops one that is gone. */
@Serializable
data class NotificationState(val on: Boolean = false)

/** The public key to register with at Google. */
@Serializable
data class NotificationServerKey(val googleKey: String)

@Serializable
data class PairResponse(
    val deviceId: String = "",
    val deviceLabel: String = "",
    val token: String,
    val hostId: String? = null,
    /** Whether this phone may connect other devices with the computer. */
    val connects: Boolean = false,
) {
    override fun toString(): String = "PairResponse(deviceId=$deviceId, token=hidden)"
}

/** What the user said in a recording. */
@Serializable
data class DictationResponse(val text: String = "")

@Serializable
data class SearchRequest(val query: String)

/** Chats that match a search, active ones first. */
@Serializable
data class SearchResults(
    val hits: List<SearchHit> = emptyList(),
    /** Whether more chats match than [hits] has. */
    val more: Boolean = false,
)

@Serializable
data class SearchHit(
    val chatId: String,
    val title: String = "",
    val providerLabel: String = "",
    val archived: Boolean = false,
    val updatedAtSecs: Long = 0,
    /** Position of the first matching message in the chat; `null` when only the title matches. */
    val messageIndex: Int? = null,
    /** How many prompts and replies match. */
    val matchingMessages: Int = 0,
    /** The text around the first match. */
    val snippet: List<SnippetPart> = emptyList(),
)

@Serializable
data class SnippetPart(val text: String, val match: Boolean = false)
