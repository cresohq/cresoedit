package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.ApiException
import dev.creso.edit.api.CallConnection
import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.CompanionApi
import dev.creso.edit.api.CreateChatRequest
import dev.creso.edit.api.GitOverview
import dev.creso.edit.api.LiveConnection
import dev.creso.edit.api.LoadedChat
import dev.creso.edit.api.Me
import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.api.PilotStatus
import dev.creso.edit.api.Routine
import dev.creso.edit.api.Workspace
import dev.creso.edit.api.WorkspaceChats
import dev.creso.edit.live.ChatRef
import dev.creso.edit.live.DecodedChat
import dev.creso.edit.live.LinkEnd
import dev.creso.edit.live.LinkStatus
import dev.creso.edit.live.LiveChat
import dev.creso.edit.live.LiveEvent
import dev.creso.edit.live.LiveSocket
import dev.creso.edit.live.decodeChat
import dev.creso.edit.logic.Times
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.datetime.LocalTime
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

enum class HomeTab { Chats, Archive, Git, Pilot, Routines }

/** A chat that was asked for in [workspace]; [onOpened] is called right after it opened. */
internal class NextChat(val workspace: String, private val request: CreateChatRequest, val onOpened: (ChatRef) -> Unit) {
    /** Whether [chat], which is new in the list, can be this one. Somebody may start others at the same time. */
    fun matches(chat: ChatSummary): Boolean =
        (chat.provider.isEmpty() || chat.provider == request.provider) && (request.initialPrompt != null || chat.messageCount == 0)
}

/** What a session needs from the rest of the app. */
class SessionEnvironment(
    /** Runs on the main thread; all state is changed there. */
    val scope: CoroutineScope,
    /** Reads JSON, off the main thread. */
    val work: CoroutineDispatcher,
    val times: Times,
    val toasts: Toasts,
    /** Hears of dictated messages and of every new state of the open chat. */
    val spoken: SpokenReplies,
    /** The open chat was closed, or another one took its place. */
    val onChatLeft: () -> Unit,
    /** The computer reported its name and theme. */
    val onMe: (Me) -> Unit,
    /** The computer no longer knows this device. */
    val onRevoked: () -> Unit,
    /** The user sees a chat, or Creso Pilot of a project when it is `null`. */
    val onSeen: (workspace: String, chat: ChatRef?) -> Unit = { _, _ -> },
    /** The computer sent the chats of a project. */
    val onChats: (workspace: String, chats: List<ChatSummary>) -> Unit = { _, _ -> },
    val onProjects: (List<Workspace>) -> Unit = {},
)

/**
 * Everything the app knows about one computer. It stays in memory when the app shows another
 * computer, but only a [connect]ed session has a live connection.
 */
class ComputerSession(
    val api: CompanionApi,
    openLive: suspend () -> LiveConnection,
    internal val env: SessionEnvironment,
    /** Opens the connection of a Live call. */
    internal val openCall: suspend () -> CallConnection = { throw NoAnswerException() },
) {
    var link by mutableStateOf(LinkStatus.Connecting)
        private set
    var revoked by mutableStateOf(false)
        private set

    /** Whether the computer sent anything yet; without it there is nothing to show. */
    var isLoaded by mutableStateOf(false)
        private set
    var me by mutableStateOf<Me?>(null)
        private set
    var workspaces by mutableStateOf<List<Workspace>>(emptyList())
        private set
    var selectedWorkspace by mutableStateOf<String?>(null)
        private set
    var tab by mutableStateOf(HomeTab.Chats)
        private set
    val chats = mutableStateMapOf<String, WorkspaceChats>()
    val git = mutableStateMapOf<String, GitOverview>()
    val pilot = mutableStateMapOf<String, PilotStatus>()

    /** Routines by project; absent while they are turned off on the computer. */
    val routines = mutableStateMapOf<String, List<Routine>>()
    var gitRefreshing by mutableStateOf(false)
        private set
    var openChat by mutableStateOf<OpenChat?>(null)
        private set

    /** The search above the chats; it stays while one of its hits is open. */
    val search = ChatSearch(this)

    /** The routine being created or changed; it covers the other screens. */
    var routineForm by mutableStateOf<RoutineForm?>(null)
        internal set

    private val composers = mutableMapOf<ChatRef, Composer>()
    private val live = LiveChat { sendLive(it) }
    private val socket = LiveSocket(
        open = openLive,
        isPaired = ::isPaired,
        onEvent = ::receive,
        onStatus = ::showLink,
    )
    private var connection: Job? = null
    private var loadingChat: Job? = null

    /** Grows with every resync; a slower earlier one drops its results. */
    private var resyncs = 0

    /** Set after a chat was started here, to open it as soon as the computer lists it. */
    internal var openNextChat: NextChat? = null

    /** Project whose Pilot tab already asked the computer for a fresh queue. */
    private var pilotAskedFor: String? = null

    val allowsApprovals: Boolean get() = me?.allowApprovals != false

    /** Longest title of a chat; `null` when the computer cannot rename chats. */
    val maxChatTitle: Int? get() = me?.maxChatTitleChars

    /** Connects while the app is on screen; does nothing when connected already. */
    fun connect() {
        if (connection?.isActive == true || revoked) return
        connection = env.scope.launch {
            try {
                if (socket.run() == LinkEnd.Revoked) markRevoked()
            } finally {
                live.disconnected()
            }
        }
    }

    fun disconnect() {
        connection?.cancel()
        connection = null
        link = LinkStatus.Connecting
    }

    fun retry() = socket.retry()

    private fun showLink(status: LinkStatus) {
        link = status
        if (status == LinkStatus.NotReachable) search.notReachable()
    }

    private suspend fun isPaired(): Boolean? = try {
        api.me()
        true
    } catch (error: ApiException) {
        if (error.status == 401) false else null
    }

    internal fun markRevoked() {
        if (revoked) return
        revoked = true
        env.onChatLeft()
        openChat = null
        routineForm = null
        env.onRevoked()
    }

    /** Runs a request in the background and shows why it failed. */
    internal fun request(fallback: (() -> Unit)? = null, block: suspend () -> Unit): Job = env.scope.launch {
        try {
            block()
        } catch (error: ApiException) {
            fallback?.invoke()
            report(error)
        }
    }

    internal fun report(error: ApiException) {
        if (error.status == 401) markRevoked() else env.toasts.error(error.message.orEmpty())
    }

    private suspend fun sendLive(command: JsonObject): Boolean = socket.send(command.toString())

    // Projects and tabs

    private fun show(workspace: String?) {
        if (selectedWorkspace == workspace) return
        selectedWorkspace = workspace
        search.projectChanged()
    }

    fun selectWorkspace(id: String) {
        show(id)
        pilotAskedFor = null
        reload(id)
    }

    /** Goes back to where the user was when the app was closed. */
    internal fun restorePlace(workspace: String?, lastTab: HomeTab, chat: ChatRef?) {
        show(workspace)
        tab = lastTab
        chat?.let(::openChat)
    }

    fun selectTab(next: HomeTab) {
        tab = next
        pilotAskedFor = null
        selectedWorkspace?.let {
            if (next == HomeTab.Pilot) env.onSeen(it, null)
            reload(it)
        }
        askForPilotQueue()
    }

    internal fun reload(workspace: String): Job = env.scope.launch { loadWorkspace(workspace) }

    /** Without a live connection, changes made here do not show up on their own. */
    internal fun reloadUnlessLive(workspace: String) {
        if (link != LinkStatus.Connected) reload(workspace)
    }

    private suspend fun loadWorkspace(id: String) = coroutineScope {
        val gitLoad = async { orNull { api.workspaceGit(id) } }
        val routinesLoad = async { loadRoutines(id) }
        try {
            showChats(id, api.workspaceChats(id))
        } catch (error: ApiException) {
            // The connection status already says when the computer does not answer.
            if (error.status == 401) markRevoked()
        }
        gitLoad.await()?.let { git[id] = it }
        routinesLoad.await()
        askForPilotQueue()
    }

    private suspend fun loadRoutines(id: String) {
        try {
            routines[id] = api.workspaceRoutines(id)
        } catch (error: ApiException) {
            // 404: Routines are turned off, or the computer has an older CresoEdit.
            if (error.status == 404) showRoutines(id, null)
        }
    }

    private fun showChats(id: String, loaded: WorkspaceChats) {
        chats[id] = loaded
        env.onChats(id, loaded.active)
        val runs = loaded.pilot
        // None without an open editor, which runs Creso Pilot.
        if (runs == null) pilot.remove(id) else pilot[id] = runs
    }

    private fun showRoutines(id: String, list: List<Routine>?) {
        if (list != null) {
            routines[id] = list
            return
        }
        routines.remove(id)
        if (tab == HomeTab.Routines && selectedWorkspace == id) tab = HomeTab.Chats
    }

    private suspend fun <T> orNull(block: suspend () -> T): T? = try {
        block()
    } catch (_: ApiException) {
        null
    }

    fun refreshGit() {
        val workspace = selectedWorkspace ?: return
        if (gitRefreshing) return
        gitRefreshing = true
        env.scope.launch {
            sendLive(command("refresh_git") { put("workspace_id", workspace) })
            delay(GIT_REFRESH_WAIT)
            loadWorkspace(workspace)
            gitRefreshing = false
        }
    }

    /** Opening the Pilot tab reloads a stale queue once; the computer decides what is stale. */
    private fun askForPilotQueue() {
        val workspace = selectedWorkspace ?: return
        if (tab != HomeTab.Pilot || pilotAskedFor == workspace || workspace !in pilot) return
        env.scope.launch {
            if (sendPilot(workspace, JsonPrimitive("refresh_if_stale"))) pilotAskedFor = workspace
        }
    }

    /** Presses a Pilot button: `play`, `pause`, `stop`, or `refresh`. */
    fun controlPilot(workspace: String, action: String) = pilotButton(workspace, JsonPrimitive(action))

    /** Stops one running issue. */
    fun stopPilotIssue(workspace: String, issue: Long) =
        pilotButton(workspace, buildJsonObject { putJsonObject("stop_issue") { put("issue", issue) } })

    private fun pilotButton(workspace: String, action: JsonElement) {
        env.scope.launch {
            if (!sendPilot(workspace, action)) env.toasts.error(NOT_CONNECTED)
        }
    }

    private suspend fun sendPilot(workspace: String, action: JsonElement): Boolean = sendLive(
        command("pilot_control") {
            put("workspace_id", workspace)
            put("action", action)
        },
    )

    fun openPilot(workspace: String) {
        closeChat()
        show(workspace)
        selectTab(HomeTab.Pilot)
    }

    // The open chat

    /** Whether messages can be planned for later; the desktop has a setting for it. */
    val canPlan: Boolean get() = me?.plannedMessages == true

    val offersCommands: Boolean get() = me?.promptCommands == true
    val offersFiles: Boolean get() = me?.fileMentions == true

    /** The time picked in [composer], unless planning was turned off since. */
    fun planTime(composer: Composer): LocalTime? = composer.planTime.takeIf { canPlan }

    fun composer(ref: ChatRef): Composer = composers.getOrPut(ref) { Composer() }

    /** Drafts of all chats that have one. */
    val drafts: Map<ChatRef, Draft>
        get() = composers.mapValues { it.value.draft }.filterValues { !it.isEmpty }

    fun restoreDrafts(drafts: Map<ChatRef, Draft>) {
        for ((ref, draft) in drafts) if (ref !in composers) composers[ref] = Composer(draft)
    }

    /** Opens a chat at its end, or at the message with the index [at]. */
    fun openChat(ref: ChatRef, at: Int? = null) {
        env.onSeen(ref.workspaceId, ref)
        openChat?.takeIf { it.ref == ref }?.let {
            if (at != null) it.jumpTo = at
            return
        }
        // Opened from a message of another project: its lists may not be loaded yet.
        if (selectedWorkspace != ref.workspaceId) {
            show(ref.workspaceId)
            reload(ref.workspaceId)
        }
        if (openChat != null) env.onChatLeft()
        val chat = OpenChat(ref, listed(ref), composer(ref), at)
        openChat = chat
        // Before the first connection there is nothing to ask; connecting loads the open chat too.
        if (isLoaded) loadChat(chat)
    }

    /** Loads the chat on screen again after it failed. */
    fun retryChat() {
        openChat?.let(::loadChat)
    }

    private fun loadChat(chat: OpenChat) {
        chat.loadError = null
        loadingChat?.cancel()
        loadingChat = env.scope.launch {
            try {
                loadInto(chat)
            } catch (error: ApiException) {
                if (openChat !== chat) return@launch
                when (error.status) {
                    401 -> markRevoked()
                    404 -> {
                        closeChat()
                        env.toasts.error(error.message.orEmpty())
                    }
                    else -> chat.loadError = error.message
                }
            }
        }
    }

    private suspend fun loadInto(chat: OpenChat) {
        val revision = chat.revision
        val loaded = api.chat(chat.ref.workspaceId, chat.ref.chatId)
        val decoded = decodeLoaded(loaded, chat.decoded)
        // A live update that arrived during the request is newer than this answer.
        if (openChat !== chat || chat.revision != revision) return
        show(chat, decoded)
        live.follow(chat.ref, loaded.raw, loaded.base)
    }

    private suspend fun decodeLoaded(loaded: LoadedChat, previous: DecodedChat?): DecodedChat =
        decode { decodeChat(loaded.raw, previous) } ?: throw ApiException("This chat cannot be shown. Update the app.", null)

    /** What a chat is like right now, without opening it. */
    internal suspend fun chatHead(ref: ChatRef): ChatHead =
        decodeLoaded(api.chat(ref.workspaceId, ref.chatId), null).detail.head

    fun closeChat() {
        val chat = openChat ?: return
        env.onChatLeft()
        openChat = null
        loadingChat?.cancel()
        // A message on its way may come back into its field.
        val used = !chat.composer.isEmpty || chat.composer.lastSent != null || chat.composer.unconfirmed > 0 ||
            chat.composer.rejection != null || chat.composer.speech != null
        if (!used) composers.remove(chat.ref)
        env.scope.launch { live.stop() }
        reload(chat.ref.workspaceId)
    }

    internal fun listed(ref: ChatRef): ChatSummary? = chats[ref.workspaceId]
        ?.let { it.active + it.archived }?.find { it.chatId == ref.chatId }

    /** Shows a chat's mark in the list and the open chat. */
    internal fun showMarked(ref: ChatRef, marked: Boolean) = showSummary(ref) { it.copy(marked = marked) }

    /** The title that is shown for a chat. */
    internal fun titleOf(ref: ChatRef): String? =
        (openChat?.takeIf { it.ref == ref }?.summary ?: listed(ref))?.title

    /** Changes a chat in the list and the open chat until the next update from the computer. */
    internal fun showSummary(ref: ChatRef, change: (ChatSummary) -> ChatSummary) {
        changeActive(ref.workspaceId) { list -> list.map { if (it.chatId == ref.chatId) change(it) else it } }
        openChat?.takeIf { it.ref == ref }?.showSummary(change)
    }

    internal fun changeActive(workspace: String, change: (List<ChatSummary>) -> List<ChatSummary>) {
        chats[workspace]?.let { chats[workspace] = it.copy(active = change(it.active)) }
    }

    // Live events

    private suspend fun receive(text: String) {
        val event = decode { LiveEvent.parse(text) } ?: return
        when (event) {
            is LiveEvent.Resync -> {
                pilotAskedFor = null
                live.supported = event.chatDeltas
                showWorkspaces(event.workspaces)
                isLoaded = true
                search.reconnected()
                resyncs += 1
                val resync = resyncs
                env.scope.launch { reloadAll(resync) }
            }
            is LiveEvent.Workspaces -> {
                val before = selectedWorkspace
                showWorkspaces(event.workspaces)
                selectedWorkspace?.takeIf { it != before }?.let(::reload)
            }
            is LiveEvent.Chats -> showChangedChats(event)
            is LiveEvent.ChatDelta -> showDelta(event.raw)
            is LiveEvent.Chat -> openChat?.let { chat ->
                if (event.ref == chat.ref) showUpdate(chat, event.raw)
            }
            is LiveEvent.Git -> git[event.workspace] = event.git
            is LiveEvent.Routines -> showRoutines(event.workspace, event.routines)
            is LiveEvent.Pilot -> {
                pilot[event.workspace] = event.pilot
                askForPilotQueue()
            }
            is LiveEvent.HostSettings ->
                me = me?.copy(
                    allowApprovals = event.allowApprovals,
                    plannedMessages = event.plannedMessages,
                    readAloud = event.readAloud,
                    fileMentions = event.fileMentions,
                )
            is LiveEvent.Theme -> me?.copy(hostTheme = event.theme)?.let(::showMe)
            is LiveEvent.Hint -> showHint(event)
            is LiveEvent.CommandError -> env.toasts.error(event.message)
        }
    }

    /** Reads JSON off the main thread; `null` when this app cannot read it. */
    private suspend fun <T> decode(block: () -> T): T? = withContext(env.work) {
        try {
            block()
        } catch (_: SerializationException) {
            null
        }
    }

    private fun showMe(next: Me) {
        me = next
        if (!next.chatSearch) search.clear()
        env.onMe(next)
    }

    private fun showWorkspaces(list: List<Workspace>) {
        workspaces = list
        env.onProjects(list)
        if (list.none { it.id == selectedWorkspace }) show(list.firstOrNull()?.id)
    }

    /** Loads everything on screen again, so nothing missed while disconnected stays missing. */
    private suspend fun reloadAll(resync: Int) = coroutineScope {
        launch { orNull { api.me() }?.let { if (resync == resyncs) showMe(it) } }
        launch { selectedWorkspace?.let { loadWorkspace(it) } }
        val chat = openChat ?: return@coroutineScope
        try {
            loadInto(chat)
        } catch (error: ApiException) {
            if (resync != resyncs || openChat !== chat) return@coroutineScope
            when {
                error.status == 401 -> markRevoked()
                error.status == 404 -> {
                    closeChat()
                    env.toasts.show("This chat is no longer on the computer.")
                }
                chat.detail == null -> chat.loadError = error.message
                // The connection works: over it, the computer sends the whole chat.
                else -> live.follow(chat.ref)
            }
        }
    }

    private fun showChangedChats(event: LiveEvent.Chats) {
        val before = chats[event.workspace]
        chats[event.workspace] = (before ?: WorkspaceChats()).copy(
            active = event.active,
            archived = event.archived ?: before?.archived.orEmpty(),
            providers = event.providers ?: before?.providers.orEmpty(),
        )
        env.onChats(event.workspace, event.active)
        val next = openNextChat?.takeIf { it.workspace == event.workspace }
        if (next != null) {
            val known = before?.active.orEmpty().mapTo(mutableSetOf()) { it.chatId }
            event.active.find { it.chatId !in known && next.matches(it) }?.let {
                openNextChat = null
                val ref = ChatRef(event.workspace, it.chatId)
                openChat(ref)
                next.onOpened(ref)
            }
        }
    }

    private suspend fun showDelta(event: JsonObject) {
        val chat = openChat
        val next = live.receive(event, chat?.ref) ?: return
        if (chat != null) showUpdate(chat, next)
    }

    private suspend fun showUpdate(chat: OpenChat, raw: JsonObject) {
        val decoded = decode { decodeChat(raw, chat.decoded) } ?: return
        if (openChat !== chat) return
        chat.revision += 1
        show(chat, decoded)
    }

    private fun show(chat: OpenChat, decoded: DecodedChat) {
        val setup = chat.setup
        chat.show(decoded)
        settleRejection(chat)
        val answered = setup != null && setup !== chat.setup && setup.proposal.requestId == chat.detail?.head?.setupAnswered
        if (answered && !setup.sending) env.toasts.show(SETUP_ANSWERED)
        env.spoken.shown(this, chat)
    }

    /**
     * Once the plan that the user is rejecting is no longer open, what they typed goes to the
     * message field of [chat], unless it arrived.
     */
    internal fun settleRejection(chat: OpenChat) {
        val draft = chat.composer.rejection ?: return
        val detail = chat.detail ?: return
        if (draft.sending || detail.head.rejectionReasonFor == draft.requestId) return
        chat.composer.rejection = null
        if (draft.reason.isEmpty() || draft.unconfirmed && draft.arrivedIn(detail)) return
        chat.composer.add(draft.reason, emptyList())
        env.toasts.show(if (draft.unconfirmed) REASON_UNCONFIRMED else REASON_KEPT)
    }

    private fun showHint(hint: LiveEvent.Hint) {
        val isOpen = openChat?.ref == hint.ref
        if (isOpen && hint.kind != "approval") return
        val kind = when (hint.kind) {
            "approval" -> ToastKind.Approval
            "error" -> ToastKind.Error
            else -> ToastKind.Info
        }
        val action = {
            if (hint.kind.startsWith("pilot")) openPilot(hint.ref.workspaceId) else openChat(hint.ref)
        }
        env.toasts.show(hint.text, kind, opensScreen = true, action.takeUnless { isOpen })
    }

    private companion object {
        const val GIT_REFRESH_WAIT = 450L
        const val REASON_KEPT = "The plan was already answered. Your reason is now in the message field."
        const val REASON_UNCONFIRMED =
            "No answer from CresoEdit. Your reason is now in the message field: check the chat before you send it."
        const val SETUP_ANSWERED = "The proposed changes were already answered."
        const val NOT_CONNECTED = "Not connected to the computer. Try again in a moment."

        fun command(type: String, fields: JsonObjectBuilder.() -> Unit): JsonObject =
            buildJsonObject {
                put("type", type)
                fields()
            }
    }
}
