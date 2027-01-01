package dev.creso.edit.api

import dev.creso.edit.live.LiveEvent
import dev.creso.edit.live.applyPatch
import dev.creso.edit.live.decodeChat
import dev.creso.edit.logic.Appearance
import dev.creso.edit.logic.GroupedCalls
import dev.creso.edit.logic.NotificationKinds
import dev.creso.edit.logic.RoutineDraft
import dev.creso.edit.logic.isShowable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The app against what a real CresoEdit answers and accepts. When a test here fails after the
 * fixtures were recorded again, the API change breaks this app: change the app too, or keep the
 * API compatible with the apps that are already installed.
 */
class ApiFixtureTest {
    private val transport = RecordedTransport()
    private val api = CompanionApi(transport, Dispatchers.Unconfined)
    private val limit = UsageLimit("5h Window", "5h", 61.5, 1_800_008_000)
    private val high = ThinkingLevel("effort", "high", "High")

    // Answers

    @Test
    fun theComputerAndItsThemes() = runTest {
        val me = api.me()
        assertEquals("host_name", me.hostName)
        assertTrue(me.allowApprovals && me.plannedMessages && me.accountUsage && me.manageRoutines && me.readAloud && me.chatSearch)
        assertTrue(me.promptCommands && me.fileMentions && me.chatLive && me.dictation)
        assertEquals(600, me.dictationSeconds)
        assertFalse(me.live)
        assertEquals(NotificationState(on = false), me.notifications)
        assertEquals(255, me.maxChatTitleChars)
        assertEquals("time_zone" to 3600, me.timeZone to me.utcOffsetSecs)
        val theme = assertNotNull(me.hostTheme)
        assertEquals("dark-one", theme.id)
        assertEquals(0xFF3080F0, assertNotNull(Appearance.paletteOf(theme)).accent)
        val themes = api.themes()
        assertEquals(listOf(true, false), themes.map { it.dark })
        assertTrue(themes.all { Appearance.paletteOf(it) != null })
    }

    @Test
    fun pairing() = runTest {
        transport.instead = "POST /api/v1/pair (right code)"
        assertEquals("token", api.pair("ABCD-EFGH-JKLM", "Phone").token)
        transport.instead = "POST /api/v1/pair (wrong code)"
        val error = assertFailsWith<ApiException> { api.pair("WRONG", "Phone") }
        assertEquals("Invalid or expired pairing code.", error.message)
    }

    /** The app and a computer that connects devices with each other, request by request. */
    @Test
    fun connectingDevices() = runTest {
        val exchanges = ApiFixtures.read("connect.json").field("exchanges").jsonArray.toMutableList()
        val api = CompanionApi(object : Transport {
            override suspend fun request(request: ApiRequest): ApiResponse {
                val next = exchanges.removeAt(0)
                val recorded = ApiRequest(
                    next.field("method").jsonPrimitive.content, next.field("path").jsonPrimitive.content,
                    next.field("body").takeIf { it is JsonObject },
                )
                assertEquals(recorded, request)
                return ApiResponse(next.field("status").jsonPrimitive.int, next.field("answer").toString())
            }

            override suspend fun openLive(): LiveConnection = throw NoAnswerException()
        }, Dispatchers.Unconfined)
        val other = "0123456789abcdef0123456789abcdef"
        val paired = api.pair("ABCD-EFGH-JKLM", "Phone", "phone-0000-0000-0001")
        assertEquals("host_id" to true, paired.hostId to paired.connects)
        val me = api.me()
        assertEquals("host_id", me.hostId)
        assertEquals(listOf(KnownComputer(other, "Studio")), me.connect?.computers)
        assertEquals(Ticket("ticket", "host_id", "host_name"), api.ticketFor(other, 20).copy(address = null))
        val offer = ComputerOffer(other, "Studio", listOf("http://studio:4789", "http://10.0.0.9:4789"), "ticket", "CRESO-CONNECT-1.invitation", 20)
        assertTrue(api.offer(offer).connected)
        assertFalse(api.offer(offer).connected)
        assertEquals(403, assertFailsWith<ApiException> { api.offer(offer) }.status)
        assertEquals(offer.copy(scannedAgoSecs = null), api.join(other))
        assertEquals(503, assertFailsWith<ApiException> { api.join(other) }.status)
        assertEquals(emptyList(), exchanges)
    }

    @Test
    fun errors() = runTest {
        transport.instead = "GET /api/v1/me (revoked)"
        assertEquals(401, assertFailsWith<ApiException> { api.me() }.status)
        transport.instead = null
        val gone = assertFailsWith<ApiException> { api.chat("ws-1", "gone") }
        assertEquals(404, gone.status)
        assertEquals("Chat not found", gone.message)
    }

    @Test
    fun theListsOfAProject() = runTest {
        val chats = api.workspaceChats("ws-1")
        checkSummary(chats.active.single())
        val old = chats.archived.single()
        assertEquals("old-1" to true, old.chatId to old.archived)
        assertEquals(
            listOf(
                ProviderOption(
                    "claude", "Claude Code", true,
                    listOf(ProfileOption(null, "Default"), ProfileOption("work", "Work")), "opus",
                ),
                ProviderOption("codex", "Codex"),
            ),
            chats.providers,
        )
        checkPilot(assertNotNull(chats.pilot), PilotState.Running)
    }

    private fun checkSummary(chat: ChatSummary) = assertEquals(
        ChatSummary(
            chatId = "chat-1", workspaceId = "ws-1", provider = "claude", providerLabel = "Claude Code",
            profileLabel = "Work", title = "Coupons", marked = true, selectedModel = "opus",
            runState = RunState.WaitingForApproval, hasPendingPermission = true, hasPendingPlan = true,
            hasPendingSetup = true,
            messageCount = 2, updatedAtSecs = 1_800_000_000, lastError = "Connection lost",
            backgroundTaskCount = 1, backgroundWakeup = BackgroundWakeup(1_800_000_600, "check CI"),
            usageLimitContinueAtSecs = 1_800_003_600,
        ),
        chat,
    )

    private fun checkPilot(pilot: PilotStatus, state: PilotState) {
        val run = PilotRun(
            42, "Coupons", "https://example.com/42", "Agent working", "working", 1, 1_800_000_500,
            "Claude Code", 1_799_990_000, "chat-1",
        )
        assertEquals(
            PilotStatus(
                state = state, stateLabel = "Working on 1 issue", current = run, runs = listOf(run),
                retryAt = 1_800_000_500,
                queue = listOf(PilotQueueItem(43, "Mails", listOf(42), "needs macOS")),
                results = listOf(
                    PilotResult(41, "Sorting", "merged", "Merged", "https://example.com/41", "All good", "Codex"),
                ),
                manualTests = listOf(ManualTest("#41 Sorting", false, "Try it")),
                canStart = false, startBlocker = "Sign in to GitHub first", queueLoading = true,
                queueLoadedAt = 1_799_999_990, error = "GitHub did not answer",
            ),
            pilot,
        )
    }

    @Test
    fun chatsFoundOnTheComputer() = runTest {
        transport.instead = "POST /api/v1/workspaces/ws-1/search"
        val snippet = listOf(SnippetPart("Plan", true), SnippetPart(" **"), SnippetPart("coupons", true), SnippetPart("**"))
        val hits = listOf(
            SearchHit("chat-1", "Coupons", "Claude Code", false, 1_800_000_000, 0, 1, snippet),
            SearchHit("old-1", "Old chat", "Codex", true, 1_790_000_000, 0, 1, snippet),
        )
        assertEquals(SearchResults(hits), api.searchChats("ws-1", "PLAN coupons"))
    }

    @Test
    fun gitAndRoutines() = runTest {
        assertEquals(
            GitOverview(
                isRepo = true, branch = "main", upstream = "origin/main", ahead = 2, behind = 1, inMerge = true,
                staged = listOf(GitFile("src/new.rs", "src/old.rs", "R")),
                unstaged = listOf(GitFile("src/lib.rs", badge = "M")),
                untracked = listOf(GitFile("notes.md", badge = "?")),
                conflicted = listOf(GitFile("Cargo.toml", badge = "U")),
            ),
            api.workspaceGit("ws-1"),
        )
        assertEquals(listOf(routine(paused = false)), api.workspaceRoutines("ws-1"))
    }

    @Test
    fun theFormOfARoutine() = runTest {
        val ends = JsonObject(mapOf("after_runs" to JsonPrimitive(10)))
        val shown = RoutineDetails(
            id = "r-1", version = "v-1", name = "Update dependencies", prompt = "Update what is safe",
            schedule = RoutineSchedule("custom", 2, "weeks", listOf("mon", "thu"), time = "08:00", start = "2027-01-04", ends = ends),
            provider = "claude", profileId = "work", model = "opus", thinking = Thinking("effort", "high"),
            folder = "worktree", catchUp = true, today = "2027-01-15", timeZone = "time_zone", utcOffsetSecs = 3600,
        )
        assertEquals(shown, api.routine("ws-1", "r-1"))
        assertEquals(shown.copy(id = null, version = null), api.newRoutine("ws-1"))
        assertEquals(shown.schedule, RoutineDraft.of(shown).fields().schedule)
        val gone = assertFailsWith<ApiException> { api.routine("ws-1", "gone") }
        assertEquals(404 to "gone", gone.status to gone.code)
        assertEquals("This routine was deleted.", gone.message)
    }

    private fun routine(paused: Boolean) = Routine(
        "r-1", "Update dependencies", "Every Monday at 08:00", 1_800_100_000, paused,
        RoutineRun("done", "Done", 1_799_900_000, "Nothing to do", "old-1", "Codex", true),
        listOf("old-1"),
    )

    @Test
    fun modelsAndUsage() = runTest {
        assertEquals(
            ProviderModels(
                listOf(CatalogModel("opus", "Opus", listOf(high))), listOf(high), "opus",
                Thinking("effort", "high"), "The list may be old",
            ),
            api.providerModels("ws-1", "claude"),
        )
        assertEquals(
            listOf(
                AccountUsage("claude", "Claude Code", "Work", "Max", listOf(limit), 120, true),
                AccountUsage("codex", "Codex", "Default", problem = "not_signed_in"),
            ),
            api.accountUsage(),
        )
    }

    @Test
    fun anOpenChat() = runTest {
        val loaded = api.chat("ws-1", "chat-1")
        assertEquals("live_base", loaded.base)
        val (head, messages) = decodeChat(loaded.raw, null).detail
        checkSummary(head.summary)
        checkHead(head)
        val (question, answer) = messages
        assertEquals(MessageRole.User to "Plan **coupons**", question.role to question.text)
        assertEquals(1_799_999_000, question.createdAtSecs)
        assertTrue(question.contextChips[0].image.isShowable())
        assertEquals("lib.rs:1-3" to "src/lib.rs", question.contextChips[1].let { it.label to it.path })
        assertEquals("One per order.", answer.thinking)
        assertEquals("claude" to true, answer.provider to answer.isStreaming)
        checkTools(answer.toolCalls)
        assertEquals(plan(PlanDecision.Accepted), answer.plan)
    }

    private fun checkHead(head: ChatHead) = assertEquals(
        ChatHead(
            summary = head.summary,
            models = listOf(ModelInfo("opus", "Opus")),
            configOptions = listOf(
                ConfigOption("effort", "thought_level", "Effort", "high", listOf(ConfigChoice("high", "High"))),
            ),
            pendingPermission = PermissionRequest(
                "perm-1", "Run a command", "Runs the tests", "cargo test", "/home/dev/shop/Cargo.toml",
                listOf(
                    PermissionOption("allow", "Allow", PermissionKind.AllowOnce),
                    PermissionOption("always", "Always Allow", PermissionKind.AllowAlways),
                    PermissionOption("reject", "Reject", PermissionKind.RejectOnce),
                    PermissionOption("never", "Never", PermissionKind.RejectAlways),
                ),
            ),
            pendingPlan = plan(PlanDecision.Pending),
            rejectionReasonFor = "plan-1",
            pendingSetup = SetupProposal(
                "setup-1", "Larger text in the terminal",
                listOf(
                    SetupChange("Setting", "terminal.font_size", "13", "15", "Already set to this value.", checked = true),
                    SetupChange("MCP server", "docs", new = "npx docs-server", onComputer = true),
                ),
            ),
            setupAnswered = "setup-0",
            queueItems = listOf(QueuedPrompt(7, "Then the tests", 1)),
            scheduledItems = listOf(ScheduledPrompt(3, "Good morning", 1, 1_800_010_000)),
            connectingPromptId = 7, offersSteering = true, canSteer = true,
            backgroundTasks = listOf(BackgroundTask("task-1", "dev server", "npm run dev", "Shell · npm run dev", true)),
            supportsImages = true,
            switch = SwitchOptions(
                listOf(AccountOption("work", "Work", true)), ApiKeyChoice(false, true, "API key"),
                listOf(ProviderChoice("codex", "Codex")), true,
            ),
            usageLimits = listOf(limit),
        ),
        head,
    )

    private fun checkTools(tools: List<ToolCall>) {
        val grouped = GroupedCalls.of(tools)
        assertEquals(
            listOf(ToolCall("t-1", "Read", "src/lib.rs", "mod cart;", ToolStatus.Completed, listOf("src/lib.rs"))),
            grouped.calls,
        )
        val block = grouped.subagents.single()
        val subagent = Subagent("Explore", "Find the cart", "Find it", "In src/cart", ToolStatus.Completed)
        assertEquals(subagent, block.launch.subagent)
        assertEquals(ToolStatus.Failed, block.children.single().status)
    }

    private fun plan(decision: PlanDecision) = AgentPlan(
        "plan-1", "Coupons", "One per order", "1. Add a type",
        listOf(PlanTodo("a", "Type", TodoStatus.Completed), PlanTodo("b", "Server", TodoStatus.InProgress)),
        listOf(PlanPhase("Later", listOf(PlanTodo("c", "Mail")))),
        decision,
    )

    @Test
    fun anArchivedChat() = runTest {
        val loaded = api.chat("ws-1", "old-1")
        assertNull(loaded.base)
        val chat = decodeChat(loaded.raw, null).detail
        assertTrue(chat.summary.archived)
        assertEquals("Plan **coupons**", chat.messages.single().text)
    }

    @Test
    fun whatAMessageCanMention() = runTest {
        assertEquals(
            PromptCommands(
                listOf(
                    PromptCommand("compact", "Shorten the conversation"),
                    PromptCommand("review", "Review changes", "pull request"),
                ),
                listOf(PromptSkill("tests", "Write tests first.")),
            ),
            api.promptCommands("ws-1", "chat-1"),
        )
        val files = listOf(FileMatch("src/cart.rs"), FileMatch("src", folder = true))
        assertEquals(files, api.findFiles("ws-1", "cart"))
    }

    // Live events

    @Test
    fun everyLiveEventIsRead() {
        val events = ApiFixtures.read("live.json").field("events").jsonObject
        val read = events.mapValues { (_, event) -> LiveEvent.parse(event.toString()) }
        assertEquals(setOf("pong"), read.filterValues { it == null }.keys, "events this app does not know")

        val resync = assertIs<LiveEvent.Resync>(read["resync"])
        assertTrue(resync.chatDeltas)
        val project = Workspace("ws-1", "shop", "/home/dev/shop", 1, 1, 4, true, setupCount = 1)
        assertEquals(listOf(project), resync.workspaces)
        assertEquals(listOf(project), assertIs<LiveEvent.Workspaces>(read["workspaces_updated"]).workspaces)
        val chats = assertIs<LiveEvent.Chats>(read["workspace_chats_changed"])
        assertEquals("ws-1" to RunState.Idle, chats.workspace to chats.active.single().runState)
        assertNull(chats.archived, "unchanged lists are left out")
        assertEquals("next", assertIs<LiveEvent.Git>(read["git_updated"]).git.branch)
        checkPilot(assertIs<LiveEvent.Pilot>(read["pilot_updated"]).pilot, PilotState.Paused)
        assertEquals(listOf(routine(paused = true)), assertIs<LiveEvent.Routines>(read["routines_updated"]).routines)
        assertEquals(LiveEvent.HostSettings(allowApprovals = false, plannedMessages = true, readAloud = true, fileMentions = true), read["host_settings_updated"])
        assertEquals("light-one", assertIs<LiveEvent.Theme>(read["host_theme_updated"]).theme.id)
        assertEquals("shop · Coupons: Agent finished turn", assertIs<LiveEvent.Hint>(read["notification_hint"]).text)
        assertEquals(LiveEvent.CommandError("The project window is closed"), read["command_error"])
    }

    @Test
    fun chatDifferencesLeadToTheSameChat() {
        val chat = ApiFixtures.read("live.json").field("chat")
        var raw = chat.field("start").jsonObject
        var decoded = decodeChat(raw, null)
        for (delta in chat.field("deltas").jsonArray) {
            raw = applyPatch(raw, delta.field("patch")).jsonObject
            decoded = decodeChat(raw, decoded)
        }
        assertEquals<JsonObject>(chat.field("end").jsonObject, raw)
        assertEquals(decodeChat(raw, null).detail, decoded.detail)
        assertEquals("Here is the plan 👋.", decoded.detail.messages[1].text)
        assertNull(decoded.detail.head.pendingPermission)
        assertNull(decoded.detail.head.pendingSetup)
        assertEquals("setup-1", decoded.detail.head.setupAnswered)
        assertEquals(emptyList(), decoded.detail.head.queueItems)
    }

    // Requests

    @Test
    fun theComputerAcceptsEveryRequestOfThisApp() = runTest {
        val home = "ws-1"
        val chat = "chat-1"
        transport.instead = "POST /api/v1/pair (right code)"
        api.pair("ABCD-EFGH-JKLM", "Phone")
        transport.instead = null
        api.me()
        api.themes()
        api.accountUsage()
        transport.instead = "GET /api/v1/usage"
        api.refreshAccountUsage()
        transport.instead = null
        api.workspaceChats(home)
        transport.instead = "POST /api/v1/workspaces/ws-1/search"
        api.searchChats(home, "PLAN coupons")
        transport.instead = null
        api.workspaceGit(home)
        api.workspaceRoutines(home)
        api.providerModels(home, "claude")
        api.chat(home, chat)
        api.createChat(home, CreateChatRequest("claude", "work", "opus", "Hello", Thinking("effort", "high")))
        val image = InlineImage("image/png", imageOfPrompt())
        api.sendPrompt(home, chat, SendPromptRequest("Hello", listOf(image), "send-1"))
        val files = listOf(FileMention("src/cart.rs", "@cart.rs"))
        val skills = listOf(SkillMention("tests", "/tests"))
        api.sendPrompt(home, chat, SendPromptRequest("/tests for @cart.rs", emptyList(), "send-2", files, skills))
        api.promptCommands(home, chat)
        transport.instead = "GET /api/v1/workspaces/ws-1/files?q=cart"
        api.findFiles(home, "my cart")
        transport.instead = null
        api.sendQueuedNow(home, chat, 7)
        api.steerQueued(home, chat, 7)
        api.editQueued(home, chat, 7, EditPromptRequest("Then the tests", "Then all tests"))
        api.removeQueued(home, chat, 7)
        api.schedule(home, chat, SchedulePromptRequest("Later", 1_800_000_000))
        api.schedule(home, chat, SchedulePromptRequest("/tests for @cart.rs", 1_800_000_000, files, skills))
        api.sendScheduledNow(home, chat, 3)
        api.removeScheduled(home, chat, 3)
        api.cancelTurn(home, chat)
        api.stopBackgroundTask(home, chat, "task-1")
        api.cancelWakeup(home, chat)
        api.cancelUsageLimitContinue(home, chat)
        api.answerPermission(home, chat, PermissionAnswer("perm-1", "allow"))
        api.answerPlan(home, chat, PlanAnswer("plan-1", true))
        api.answerPlan(home, chat, PlanAnswer("plan-1", false, "One coupon per order"))
        api.answerSetup(home, chat, SetupAnswer("setup-1", true, listOf(0)))
        api.setOption(home, chat, SetOptionRequest("effort", "high"))
        api.switchAccount(home, chat, SwitchAccountRequest(profileId = "home"))
        api.switchAccount(home, chat, SwitchAccountRequest(useApiKey = true))
        api.switchProvider(home, chat, "codex")
        api.setMarked(home, chat, true)
        api.renameChat(home, chat, "Cart rework")
        api.archive(home, chat)
        api.restore(home, "old-1")
        manageRoutines(home)
        api.turnOnNotifications(notificationRequest())
        api.turnOffNotifications()
        api.prepareDictation()
        transport.instead = "POST /api/v1/dictation"
        assertEquals("Add a coupon for new customers", api.dictate("abcd".encodeToByteArray()))
        transport.instead = null
        api.logout()

        val accepted = ApiFixtures.read("requests.json").field("http").jsonArray.map {
            ApiRequest(it.field("method").jsonPrimitive.content, it.field("path").jsonPrimitive.content, it.jsonObject["body"], it.jsonObject["sound"]?.let { sound -> Pcm(sound.jsonPrimitive.content.encodeToByteArray()) })
        }
        assertEquals(accepted, transport.requests.toList())
    }

    private suspend fun manageRoutines(home: String) {
        val ends = JsonObject(mapOf("on" to JsonPrimitive("2027-06-30")))
        val custom = RoutineSchedule("custom", 2, "weeks", listOf("mon", "thu"), time = "08:30", start = "2027-01-04", ends = ends)
        val monthly = RoutineSchedule("monthly", 1, "months", monthDay = 31, time = "08:30", start = "2027-01-04")
        val fields = RoutineFields(
            "Triage", "Triage new issues", custom, "claude", "work", "opus", Thinking("effort", "high"), "worktree", false,
        )
        api.createRoutine(home, "create-1", true, fields)
        val plain = RoutineFields("Triage", "Triage new issues", monthly, "claude", folder = "project", catchUp = true)
        api.editRoutine(home, "r-1", "v-1", plain)
        api.runRoutine(home, "r-1", "run-1")
        for (action in listOf("stop", "pause", "resume")) api.controlRoutine(home, "r-1", action)
        api.deleteRoutine(home, "r-1")
    }

    private fun notificationRequest(): NotificationRequest {
        val address = "cAfe_Phone-1:" + "A1b2C3d4-_".repeat(14)
        return NotificationRequest(
            "android", address, "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8", NotificationKinds(finished = false),
        )
    }

    private fun imageOfPrompt(): String = ApiFixtures.read("requests.json").field("http").jsonArray
        .first { it.field("path").jsonPrimitive.content.endsWith("/prompt") }
        .field("body").field("images").jsonArray.single().field("data").jsonPrimitive.content
}
