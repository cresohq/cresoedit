package dev.creso.edit.demo

import dev.creso.edit.api.AccountUsage
import dev.creso.edit.api.AgentPlan
import dev.creso.edit.api.BackgroundTask
import dev.creso.edit.api.CatalogModel
import dev.creso.edit.api.ChatDetail
import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.ChatMessage
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.ConfigChoice
import dev.creso.edit.api.ConfigOption
import dev.creso.edit.api.ContextChip
import dev.creso.edit.api.FileMatch
import dev.creso.edit.api.FileMatches
import dev.creso.edit.api.GitFile
import dev.creso.edit.api.GitOverview
import dev.creso.edit.api.HostTheme
import dev.creso.edit.api.ManualTest
import dev.creso.edit.api.MessageRole
import dev.creso.edit.api.PermissionKind
import dev.creso.edit.api.PermissionOption
import dev.creso.edit.api.PermissionRequest
import dev.creso.edit.api.PilotQueueItem
import dev.creso.edit.api.PilotResult
import dev.creso.edit.api.PilotRun
import dev.creso.edit.api.PilotState
import dev.creso.edit.api.PilotStatus
import dev.creso.edit.api.PlanDecision
import dev.creso.edit.api.PlanTodo
import dev.creso.edit.api.ProfileOption
import dev.creso.edit.api.PromptCommand
import dev.creso.edit.api.PromptCommands
import dev.creso.edit.api.PromptSkill
import dev.creso.edit.api.ProviderModels
import dev.creso.edit.api.ProviderOption
import dev.creso.edit.api.RoutineFields
import dev.creso.edit.api.RoutineRun
import dev.creso.edit.api.RoutineSchedule
import dev.creso.edit.api.RunState
import dev.creso.edit.api.SetupChange
import dev.creso.edit.api.SetupProposal
import dev.creso.edit.api.Subagent
import dev.creso.edit.api.ThinkingLevel
import dev.creso.edit.api.TodoStatus
import dev.creso.edit.api.ToolCall
import dev.creso.edit.api.ToolStatus
import dev.creso.edit.api.UsageLimit
import dev.creso.edit.api.Workspace

/** The made-up projects and chats of the demo. All times are relative to [now]. */
internal class DemoContent(private val now: Long) {
    val workspaces = listOf(
        Workspace(SHOP, "coffee-shop", "/home/demo/coffee-shop", gitDirtyCount = 4, windowOpen = true),
        Workspace(BLOG, "travel-blog", "/home/demo/travel-blog"),
    )

    val providers = listOf(
        ProviderOption("claude", "Claude Code", true, listOf(ProfileOption(null, "Default")), "opus"),
        ProviderOption("codex", "Codex", true, listOf(ProfileOption(null, "Default"))),
    )

    val models = ProviderModels(
        models = listOf(CatalogModel("opus", "Opus", LEVELS), CatalogModel("sonnet", "Sonnet", LEVELS)),
        defaultThinking = LEVELS,
        preferredModel = "opus",
    )

    val chats: List<ChatDetail> = listOf(uploadTest(), checkoutPlan(), darkMode(), imprint(), largerText(), readme())

    /** What `/` offers. */
    val commands = PromptCommands(
        listOf(
            PromptCommand("compact", "Shorten the conversation so far"),
            PromptCommand("review", "Review the open changes", "branch or pull request"),
        ),
        listOf(
            PromptSkill("changelog", "Write a short changelog entry for this change."),
            PromptSkill("tests", "Add tests for the changed code and run them."),
        ),
    )

    /** The files and folders whose path contains [query]; those named like it come first. */
    fun files(query: String): FileMatches = FileMatches(
        FILES.filter { it.path.contains(query, ignoreCase = true) }
            .sortedByDescending { it.name.startsWith(query, ignoreCase = true) },
    )

    val git = GitOverview(
        isRepo = true,
        branch = "feature/checkout",
        upstream = "origin/feature/checkout",
        ahead = 2,
        staged = listOf(GitFile("src/cart/total.ts", badge = "M")),
        unstaged = listOf(GitFile("src/upload/upload.test.ts", badge = "M"), GitFile("README.md", badge = "M")),
        untracked = listOf(GitFile("src/cart/coupon.ts", badge = "?")),
    )

    val pilot = PilotStatus(
        state = PilotState.Running,
        stateLabel = "Working on 1 issue",
        runs = listOf(
            PilotRun(
                42, "Remember the last used address", "https://github.com/cresohq/cresoedit",
                phase = "Implementing", slot = 1, provider = "Claude Code", startedAt = now - 14 * MINUTE,
            ),
        ),
        queue = listOf(PilotQueueItem(43, "Show coupons in the cart"), PilotQueueItem(44, "Coupon e-mails", listOf(43))),
        results = listOf(PilotResult(41, "Sort products by price", "merged", "Merged", provider = "Codex")),
        manualTests = listOf(ManualTest("#41 Sort products by price", false, "1. Open the shop\n2. Tap **Sort**")),
        queueLoadedAt = now - 5 * MINUTE,
    )

    val routines = listOf(
        DemoRoutine(
            "deps",
            RoutineFields(
                "Update dependencies", "Update the dependencies that have a new minor version and run the tests.",
                RoutineSchedule("weekly", 1, "weeks", listOf("mon"), time = "08:00", start = "2026-01-05"),
                "codex", folder = "worktree", catchUp = true,
            ),
            lastRun = RoutineRun("done", "Done", now - 5 * DAY, provider = "Codex"),
        ),
        DemoRoutine(
            "links",
            RoutineFields(
                "Check broken links", "Open every link of the shop and list the ones that no longer work.",
                RoutineSchedule("daily", time = "07:30", start = "2026-01-05"),
                "claude", folder = "project", catchUp = false,
            ),
            paused = true,
        ),
    )

    val usage = listOf(
        AccountUsage("claude", "Claude Code", "Demo account", "Max", limits(), ageSecs = 40),
        AccountUsage("codex", "Codex", "Demo account", "Plus", listOf(limits().first().copy(usedPercent = 12.0)), 200),
    )

    private fun limits() = listOf(
        UsageLimit("5-hour limit", "5h", 38.0, now + 2 * HOUR + 14 * MINUTE),
        UsageLimit("Weekly limit", "Week", 74.0, now + 3 * DAY),
    )

    private fun uploadTest() = chat(
        "upload", "Fix the flaky upload test", ageSecs = MINUTE,
        messages = listOf(
            user(1, "The upload test fails every few runs on CI. Can you find out why?"),
            reply(
                2,
                "The test waits a fixed 200 ms for the upload. On a busy machine that is too short.\n\n" +
                    "I changed it to wait for the event instead:\n\n" +
                    "```ts\nawait once(upload, \"finished\");\nexpect(upload.state).toBe(\"done\");\n```\n\n" +
                    "Next I run the test **50 times** to be sure.",
                thinking = "The failure only shows under load, so timing is the first suspect.",
                tools = listOf(
                    ToolCall("r1", "Read", "src/upload/upload.test.ts", "120 lines", ToolStatus.Completed),
                    ToolCall("g1", "Search", "setTimeout in src/upload", "3 matches", ToolStatus.Completed),
                    ToolCall(
                        "e1", "Edit", "src/upload/upload.test.ts", "1 change", ToolStatus.Completed,
                        listOf("src/upload/upload.test.ts"),
                    ),
                ),
            ),
        ),
    ) {
        copy(
            summary = summary.copy(runState = RunState.WaitingForApproval, hasPendingPermission = true),
            pendingPermission = PermissionRequest(
                "perm-1", "Run a command", command = "npm test -- upload --repeat 50",
                options = listOf(
                    PermissionOption("allow", "Allow", PermissionKind.AllowOnce),
                    PermissionOption("always", "Always Allow", PermissionKind.AllowAlways),
                    PermissionOption("reject", "Reject", PermissionKind.RejectOnce),
                ),
            ),
        )
    }

    private fun checkoutPlan(): ChatDetail {
        val plan = AgentPlan(
            "plan-1", "Coupons in the checkout", "Customers can enter one coupon per order.",
            "## Steps\n\n1. Add a `Coupon` type\n2. Check it on the server\n3. Show the discount\n\n" +
                "| Coupon | Discount |\n| --- | --- |\n| WELCOME | 10 % |\n| BEANS | 5 € |",
            todos = listOf(
                PlanTodo("1", "Coupon type and tests", TodoStatus.Completed),
                PlanTodo("2", "Server check", TodoStatus.InProgress),
                PlanTodo("3", "Field in the checkout"),
            ),
            decision = PlanDecision.Pending,
        )
        return chat(
            "plan", "Coupons in the checkout", ageSecs = 12 * MINUTE,
            messages = listOf(
                user(1, "Plan coupons for the checkout. One per order is enough."),
                reply(2, "Here is my plan. Tell me when I can start.").copy(plan = plan),
            ),
        ) { copy(summary = summary.copy(hasPendingPlan = true), pendingPlan = plan, rejectionReasonFor = plan.requestId) }
    }

    private fun darkMode() = chat(
        "dark", "Dark mode for the menu", ageSecs = 2 * HOUR,
        messages = listOf(
            user(1, "Add a dark mode to the menu page.", listOf(ContextChip("menu.css", "src/menu.css"))),
            reply(
                2,
                "The menu follows the system setting now.\n\n- [x] Colors as variables\n- [x] Photos dimmed a little\n" +
                    "- [ ] Icons for the drinks\n\nSee `src/menu.css` for the new variables.",
                tools = listOf(
                    ToolCall(
                        "a1", "Task", "Check the contrast", "All texts reach 4.5 : 1.", ToolStatus.Completed,
                        subagent = Subagent("Contrast check", "Check the contrast of all menu texts"),
                    ),
                    ToolCall("a2", "Read", "src/menu.css", "88 lines", ToolStatus.Completed, parentCallId = "a1"),
                ),
            ),
        ),
    ) {
        copy(
            summary = summary.copy(marked = true, backgroundTaskCount = 1),
            backgroundTasks = listOf(BackgroundTask("dev", "dev server", label = "npm run dev", canStop = true)),
        )
    }

    private fun imprint() = chat(
        "photos", "Resize the travel photos", ageSecs = DAY, workspace = BLOG,
        messages = listOf(
            user(1, "The photos are too large for phones. Make smaller copies."),
            reply(2, "Done: 24 photos got a copy with 1200 pixels. The pages load about four times faster."),
        ),
    ) { this }

    private fun largerText() = chat(
        "setup", "Larger text for writing", ageSecs = 5 * MINUTE, workspace = BLOG,
        messages = listOf(
            user(1, "The text in CresoEdit is too small for writing. Can you change that?"),
            reply(2, "I propose three changes. You choose which of them CresoEdit applies."),
        ),
    ) {
        copy(
            summary = summary.copy(runState = RunState.Working, hasPendingSetup = true),
            pendingSetup = SetupProposal(
                "setup-1", "Larger text, and long lines that wrap",
                listOf(
                    SetupChange("Setting", "font_size", "14", "16", checked = true),
                    SetupChange("Setting", "soft_wrap", "false", "true", checked = true),
                    SetupChange("MCP server", "dictionary", new = "npx dictionary-server", onComputer = true),
                ),
            ),
        )
    }

    private fun readme() = chat(
        "readme", "Write a README", ageSecs = 6 * DAY,
        messages = listOf(
            user(1, "Write a short README."),
            reply(2, "The README explains how to start the shop and run its tests."),
        ),
    ) { copy(summary = summary.copy(archived = true)) }

    /** A new chat, or one of the samples. */
    fun chat(
        id: String,
        title: String,
        ageSecs: Long,
        messages: List<ChatMessage> = emptyList(),
        workspace: String = SHOP,
        provider: String = "claude",
        change: ChatHead.() -> ChatHead,
    ): ChatDetail {
        val dated = messages.mapIndexed { index, message ->
            message.copy(createdAtSecs = now - ageSecs - (messages.size - index) * MINUTE)
        }
        val head = ChatHead(
            summary = ChatSummary(
                chatId = id,
                workspaceId = workspace,
                provider = provider,
                providerLabel = providers.first { it.provider == provider }.displayName,
                title = title,
                marked = false,
                selectedModel = "opus",
                messageCount = messages.size,
                updatedAtSecs = now - ageSecs,
            ),
            configOptions = listOf(
                option("model", "Model", "opus", "opus" to "Opus", "sonnet" to "Sonnet"),
                option("effort", "Thinking", "medium", "low" to "Low", "medium" to "Medium", "high" to "High"),
                option("creso_permission", "Permissions", "ask", "ask" to "Ask", "auto" to "Allow edits"),
            ),
            supportsImages = true,
            usageLimits = limits(),
        )
        return ChatDetail(head.change(), dated)
    }

    private fun option(id: String, label: String, current: String, vararg choices: Pair<String, String>) =
        ConfigOption(id, id, label, current, choices.map { ConfigChoice(it.first, it.second) })

    private fun user(id: Long, text: String, chips: List<ContextChip> = emptyList()) =
        ChatMessage(id, MessageRole.User, text, contextChips = chips)

    private fun reply(id: Long, text: String, thinking: String = "", tools: List<ToolCall> = emptyList()) =
        ChatMessage(id, MessageRole.Assistant, text, thinking, tools, provider = "claude")

    companion object {
        const val SHOP = "demo-shop"
        const val BLOG = "demo-blog"
        private const val MINUTE = 60L
        private const val HOUR = 60 * MINUTE
        private const val DAY = 24 * HOUR
        private val LEVELS = listOf("low" to "Low", "medium" to "Medium", "high" to "High")
            .map { ThinkingLevel("effort", it.first, it.second) }

        private val FILES = listOf(
            "README.md", "package.json", "public/menu photo.jpg", "src/cart/cart.ts", "src/cart/coupon.ts",
            "src/cart/total.ts", "src/checkout/address.ts", "src/menu.css", "src/upload/upload.test.ts", "src/upload/upload.ts",
        ).map(::FileMatch) + listOf("src", "src/cart", "src/checkout", "src/upload", "public").map { FileMatch(it, folder = true) }

        val THEMES = listOf(
            theme("creso-dark", "Creso Dark", true, "#0c0f14", "#141922", "#1b2230", "#edf2f7", "#8b9bb4", "#38bdf8", "#06131c"),
            theme("espresso", "Espresso", true, "#1a1412", "#241c19", "#2f2521", "#f3e9e2", "#b39c8e", "#e0a458", "#221507"),
            theme("creso-light", "Creso Light", false, "#f4f6f9", "#ffffff", "#eef2f7", "#111827", "#5a687c", "#0284c7", "#ffffff"),
        )

        private fun theme(
            id: String,
            name: String,
            dark: Boolean,
            background: String,
            surface: String,
            elevated: String,
            text: String,
            muted: String,
            accent: String,
            accentText: String,
        ) = HostTheme(
            id, name, dark, background, surface, elevated, elevated, elevated, text, muted, accent, accentText,
            ok = if (dark) "#22c55e" else "#16a34a",
            warn = if (dark) "#f59e0b" else "#d97706",
            danger = if (dark) "#ef4444" else "#dc2626",
        )
    }
}
