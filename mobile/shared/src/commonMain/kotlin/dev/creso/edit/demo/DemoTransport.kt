package dev.creso.edit.demo

import dev.creso.edit.api.AccountUsageResponse
import dev.creso.edit.api.AgentPlan
import dev.creso.edit.api.ApiRequest
import dev.creso.edit.api.ApiResponse
import dev.creso.edit.api.ChatDetail
import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.ContextChip
import dev.creso.edit.api.CreateChatRequest
import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.DictationResponse
import dev.creso.edit.api.EditPromptRequest
import dev.creso.edit.api.LiveConnection
import dev.creso.edit.api.MarkRequest
import dev.creso.edit.api.Me
import dev.creso.edit.api.MessageRole
import dev.creso.edit.api.PermissionAnswer
import dev.creso.edit.api.PlanAnswer
import dev.creso.edit.api.PlanDecision
import dev.creso.edit.api.QueuedPrompt
import dev.creso.edit.api.ReadAloudConnection
import dev.creso.edit.api.ReadAloudEvent
import dev.creso.edit.api.ReadAloudReason
import dev.creso.edit.api.RenameChatRequest
import dev.creso.edit.api.RunState
import dev.creso.edit.api.SchedulePromptRequest
import dev.creso.edit.api.ScheduledPrompt
import dev.creso.edit.api.SearchRequest
import dev.creso.edit.api.SendPromptRequest
import dev.creso.edit.api.SetOptionRequest
import dev.creso.edit.api.SetupAnswer
import dev.creso.edit.api.ThemeList
import dev.creso.edit.api.Transport
import dev.creso.edit.api.WorkspaceChats
import dev.creso.edit.logic.Chime
import dev.creso.edit.logic.Times
import io.ktor.http.decodeURLQueryComponent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.put

/**
 * A made-up computer inside the app, to try it without CresoEdit (and for store reviews). It
 * answers the same requests as the real one, so the demo runs through all of the app's code.
 */
class DemoTransport(
    private val scope: CoroutineScope,
    private val times: Times,
    private val deviceLabel: String = "This phone",
) : Transport {
    private val content = DemoContent(times.nowSecs())
    private val routines = DemoRoutines(scope, times, content.routines, content.providers) { workspace, list ->
        live?.emit("routines_updated") {
            put("workspace_id", workspace)
            put("routines", json(list))
        }
    }
    private val chats = content.chats.associateBy { it.summary.chatId }.toMutableMap()
    private val turns = mutableMapOf<String, Job>()

    /** What came with queued and planned messages, by their IDs. */
    private val waiting = mutableMapOf<Long, SendPromptRequest>()
    private var live: DemoConnection? = null
    private var lastId = 1_000L

    override suspend fun request(request: ApiRequest): ApiResponse {
        delay(ANSWER_DELAY)
        val path = request.path.removePrefix("/api/v1/").substringBefore('?').split('/')
        val answer = when (path.first()) {
            "me" -> json(ME)
            "themes" -> json(ThemeList(DemoContent.THEMES))
            "usage" -> json(AccountUsageResponse(content.usage))
            "dictation" -> if (path.size == 1) json(DictationResponse(DICTATED)) else OK
            "workspaces" -> workspaceRequest(request, path.drop(1))
            else -> OK
        }
        return if (answer == null) NOT_FOUND else ApiResponse(200, answer.toString())
    }

    override suspend fun openLive(): LiveConnection {
        val connection = DemoConnection()
        live = connection
        connection.emit("resync") { put("workspaces", workspaces()) }
        return connection
    }

    /** The demo has no voice, so a short sound stands for the reply. */
    override suspend fun openReadAloud(path: String): ReadAloudConnection = DemoReading()

    private inline fun <reified T> json(value: T): JsonElement = CresoJson.encodeToJsonElement(value)

    private inline fun <reified T> ApiRequest.read(): T = CresoJson.decodeFromJsonElement(body ?: JsonObject(emptyMap()))

    private fun workspaceRequest(request: ApiRequest, path: List<String>): JsonElement? {
        val workspace = path.firstOrNull() ?: return null
        return when (path.getOrNull(1)) {
            "chats" -> path.getOrNull(2)?.let { chatRequest(request, it, path.drop(3)) }
                ?: if (request.method == "POST") create(workspace, request.read()) else json(lists(workspace))
            "search" -> {
                val searched = lists(workspace).let { it.active + it.archived }.map { chats.getValue(it.chatId) }
                json(DemoSearch.search(searched, request.read<SearchRequest>().query))
            }
            "git" -> json(content.git)
            "files" -> json(content.files(request.path.substringAfter("?q=", "").decodeURLQueryComponent()))
            "routines" -> routines.answer(workspace, request, path.drop(2))
            "providers" -> json(content.models)
            else -> null
        }
    }

    private fun chatRequest(request: ApiRequest, id: String, action: List<String>): JsonElement? {
        val chat = chats[id] ?: return null
        val prompt = action.getOrNull(1)?.toLongOrNull()
        when (action.firstOrNull()) {
            null -> return wire(chat)
            "prompt" -> prompt(id, request.read())
            "commands" -> return json(content.commands)
            "queue" -> queue(id, prompt ?: return null, request, action.getOrNull(2))
            "scheduled" -> scheduled(id, prompt, request, action.getOrNull(2))
            "cancel" -> stopTurn(id)
            "permission" -> {
                val answer = request.read<PermissionAnswer>()
                changeHead(id) { copy(pendingPermission = null) }
                val allowed = answer.optionId != "reject"
                startTurn(id, if (allowed) "All 50 runs passed. The test is stable now." else "Alright, I leave it as it is.")
            }
            "plan" -> answerPlan(id, request.read())
            "setup" -> answerSetup(id, request.read())
            "config" -> setOption(id, request.read())
            "mark" -> changeHead(id) { copy(summary = summary.copy(marked = request.read<MarkRequest>().marked)) }
            "title" -> changeHead(id) { copy(summary = summary.copy(title = request.read<RenameChatRequest>().title)) }
            "archive" -> {
                stopTurn(id)
                changeHead(id) { copy(summary = summary.copy(archived = true)) }
            }
            "restore" -> changeHead(id) { copy(summary = summary.copy(archived = false)) }
            "background" -> changeHead(id) {
                copy(backgroundTasks = emptyList(), summary = summary.copy(backgroundTaskCount = 0))
            }
            else -> return null
        }
        return OK
    }

    private fun create(workspace: String, request: CreateChatRequest): JsonElement {
        val id = "new-${nextId()}"
        val title = request.initialPrompt?.take(TITLE_LENGTH) ?: "New chat"
        chats[id] = content.chat(id, title, ageSecs = 0, workspace = workspace, provider = request.provider) { this }
        val prompt = request.initialPrompt
        if (prompt == null) changed(id) else prompt(id, SendPromptRequest(prompt, requestId = ""))
        return OK
    }

    private fun prompt(id: String, request: SendPromptRequest) {
        val chat = chats[id] ?: return
        if (chat.summary.runState.isBusy) {
            val item = nextId()
            waiting[item] = request
            changeHead(id) { copy(queueItems = queueItems + QueuedPrompt(item, request.prompt, request.attachments)) }
            return
        }
        addMessage(
            id,
            ChatMessage(
                nextId(), MessageRole.User, request.prompt, createdAtSecs = times.nowSecs(),
                contextChips = request.images.map { ContextChip("Photo", image = it) } +
                    request.files.map { ContextChip(it.path.substringAfterLast('/'), it.path) } +
                    request.skills.map { ContextChip(it.name) },
            ),
        )
        startTurn(id, REPLY)
    }

    private fun queue(id: String, prompt: Long, request: ApiRequest, action: String?) {
        val item = chats[id]?.head?.queueItems?.find { it.id == prompt } ?: return
        if (request.method == "PATCH") {
            val text = request.read<EditPromptRequest>().text
            changeHead(id) { copy(queueItems = queueItems.map { if (it.id == prompt) it.copy(text = text) else it }) }
            return
        }
        changeHead(id) { copy(queueItems = queueItems.filter { it.id != prompt }) }
        if (action != null) {
            stopTurn(id)
            sendWaiting(id, prompt, item.text)
        }
    }

    private val SendPromptRequest.attachments: Int get() = images.size + files.size + skills.size

    /** Sends a message that was queued or planned, with what was attached to it. */
    private fun sendWaiting(id: String, item: Long, text: String) {
        val request = waiting.remove(item) ?: SendPromptRequest(text, requestId = "")
        prompt(id, request.copy(prompt = text))
    }

    private fun scheduled(id: String, prompt: Long?, request: ApiRequest, action: String?) {
        if (prompt == null) {
            val planned = request.read<SchedulePromptRequest>()
            val request = SendPromptRequest(planned.text, requestId = "", files = planned.files, skills = planned.skills)
            val item = nextId()
            waiting[item] = request
            changeHead(id) {
                copy(scheduledItems = scheduledItems + ScheduledPrompt(item, planned.text, request.attachments, planned.sendAtSecs))
            }
            return
        }
        val item = chats[id]?.head?.scheduledItems?.find { it.id == prompt } ?: return
        changeHead(id) { copy(scheduledItems = scheduledItems.filter { it.id != prompt }) }
        if (action != null) sendWaiting(id, prompt, item.text)
    }

    private fun answerPlan(id: String, answer: PlanAnswer) {
        val decision = if (answer.accepted) PlanDecision.Accepted else PlanDecision.Rejected
        val chat = chats[id] ?: return
        val messages = chat.messages.map { message ->
            val plan: AgentPlan? = message.plan?.copy(decision = decision)
            message.copy(plan = plan)
        }
        chats[id] = chat.copy(messages = messages)
        changeHead(id) { copy(pendingPlan = null, rejectionReasonFor = null) }
        val reason = answer.reason
        if (reason != null) {
            addMessage(id, ChatMessage(nextId(), MessageRole.User, reason, createdAtSecs = times.nowSecs()))
        }
        startTurn(
            id,
            when {
                answer.accepted -> "Thanks! I start with the server check."
                reason != null -> "Thanks, that helps. I change the plan and show it to you again."
                else -> "Tell me what to change in the plan."
            },
        )
    }

    private fun answerSetup(id: String, answer: SetupAnswer) {
        changeHead(id) { copy(pendingSetup = null, setupAnswered = answer.requestId) }
        val applied = answer.checked.size
        startTurn(
            id,
            when {
                !answer.accepted -> "Alright, everything stays as it is."
                applied == 1 -> "Done: CresoEdit applied one change. You can take it back in the settings."
                else -> "Done: CresoEdit applied $applied changes. You can take them back in the settings."
            },
        )
    }

    private fun setOption(id: String, request: SetOptionRequest) = changeHead(id) {
        val model = if (request.optionId == "model") request.value else summary.selectedModel
        copy(
            configOptions = configOptions.map { if (it.id == request.optionId) it.copy(currentValue = request.value) else it },
            summary = summary.copy(selectedModel = model),
        )
    }

    // A turn: the reply appears word by word.

    private fun startTurn(id: String, text: String) {
        turns[id]?.cancel()
        changeHead(id) { copy(summary = summary.copy(runState = RunState.Working)) }
        val provider = chats[id]?.summary?.provider
        val reply = ChatMessage(nextId(), MessageRole.Assistant, isStreaming = true, createdAtSecs = times.nowSecs(), provider = provider)
        turns[id] = scope.launch {
            delay(THINKING_TIME)
            addMessage(id, reply)
            val words = text.split(' ')
            for (count in 1..words.size) {
                replaceMessage(id, reply.copy(text = words.take(count).joinToString(" ")))
                delay(WORD_TIME)
            }
            replaceMessage(id, reply.copy(text = text, isStreaming = false, answerStart = 0))
            finishTurn(id)
        }
    }

    private fun finishTurn(id: String) {
        turns.remove(id)
        changeHead(id) { copy(summary = summary.copy(runState = RunState.Idle)) }
        val next = chats[id]?.head?.queueItems?.firstOrNull() ?: return
        changeHead(id) { copy(queueItems = queueItems.drop(1)) }
        sendWaiting(id, next.id, next.text)
    }

    private fun stopTurn(id: String) {
        turns.remove(id)?.cancel()
        changeHead(id) { copy(summary = summary.copy(runState = RunState.Idle)) }
    }

    // State

    private fun nextId(): Long = ++lastId

    private fun addMessage(id: String, message: ChatMessage) = change(id) { it.copy(messages = it.messages + message) }

    private fun replaceMessage(id: String, message: ChatMessage) =
        change(id) { chat -> chat.copy(messages = chat.messages.map { if (it.id == message.id) message else it }) }

    private fun changeHead(id: String, change: ChatHead.() -> ChatHead) {
        change(id) { it.copy(head = it.head.change()) }
        changed(id)
    }

    private fun change(id: String, change: (ChatDetail) -> ChatDetail) {
        val next = change(chats[id] ?: return)
        val head = next.head
        val summary = head.summary.copy(
            messageCount = next.messages.size,
            hasPendingPermission = head.pendingPermission != null,
            hasPendingPlan = head.pendingPlan != null,
            hasPendingSetup = head.pendingSetup != null,
        )
        chats[id] = next.copy(head = head.copy(summary = summary))
        live?.emit("chat_updated") {
            put("workspace_id", summary.workspaceId)
            put("chat", wire(chats.getValue(id)))
        }
    }

    /** Tells the app about the new state in the chat list and the project badges. */
    private fun changed(id: String) {
        val workspace = chats[id]?.summary?.workspaceId ?: return
        val lists = lists(workspace)
        live?.emit("workspace_chats_changed") {
            put("workspace_id", workspace)
            put("active", json(lists.active))
            put("archived", json(lists.archived))
        }
        live?.emit("workspaces_updated") { put("workspaces", workspaces()) }
    }

    private fun lists(workspace: String): WorkspaceChats {
        val (archived, active) = chats.values.map { it.summary }.filter { it.workspaceId == workspace }
            .sortedByDescending { it.updatedAtSecs }.partition { it.archived }
        return WorkspaceChats(active, archived, content.providers, content.pilot)
    }

    private fun workspaces(): JsonElement = json(
        content.workspaces.map { workspace ->
            val active = lists(workspace.id).active
            workspace.copy(
                workingCount = active.count { it.runState == RunState.Working },
                approvalCount = active.count { it.hasPendingPermission || it.hasPendingPlan },
                setupCount = active.count { it.hasPendingSetup && !it.hasPendingPermission && !it.hasPendingPlan },
            )
        },
    )

    private fun wire(chat: ChatDetail): JsonObject {
        val head = json(chat.head) as JsonObject
        return JsonObject(head + ("messages" to JsonArray(chat.messages.map { json(it) })))
    }

    private companion object {
        const val ANSWER_DELAY = 80L
        const val THINKING_TIME = 700L
        const val WORD_TIME = 60L
        const val TITLE_LENGTH = 48
        const val DICTATED = "Find out why the checkout test fails sometimes."
        const val REPLY =
            "This is the demo, so nothing happens on a real computer. With CresoEdit on your computer, " +
                "the agent would now **read your code**, make the change, and ask you before it runs commands.\n\n" +
                "Pair a computer at the top of the app to start."
        val OK: JsonElement = buildJsonObject { put("ok", true) }
        val NOT_FOUND = ApiResponse(404, """{"error":"The demo does not have this."}""")
        val ME = Me(
            plannedMessages = true,
            hostName = "Demo Computer",
            hostTheme = DemoContent.THEMES.first(),
            accountUsage = true,
            manageRoutines = true,
            chatSearch = true,
            maxChatTitleChars = 255,
            promptCommands = true,
            fileMentions = true,
            readAloud = true,
            dictation = true,
            dictationSeconds = 600,
        )
    }
}

private class DemoReading : ReadAloudConnection {
    private val events = ArrayDeque(listOf(ReadAloudEvent.Sound(Chime.PCM), ReadAloudEvent.Ended(ReadAloudReason.Done)))

    override suspend fun receive(): ReadAloudEvent? = events.removeFirstOrNull()

    override fun close() = events.clear()
}

/** The live connection into the demo. */
private class DemoConnection : LiveConnection {
    private val events = Channel<String>(Channel.UNLIMITED)

    fun emit(type: String, fields: JsonObjectBuilder.() -> Unit) {
        val event = buildJsonObject {
            put("type", type)
            fields()
        }
        events.trySend(event.toString())
    }

    override suspend fun receive(): String? = events.receiveCatching().getOrNull()

    override suspend fun send(text: String): Boolean {
        if ("\"ping\"" in text) emit("pong") {}
        return true
    }

    override suspend fun closeCode(): Int? = null

    override fun close() {
        events.close()
    }
}
