package dev.creso.edit.session

import dev.creso.edit.api.ApiRequest
import dev.creso.edit.api.ApiResponse
import dev.creso.edit.api.CompanionApi
import dev.creso.edit.api.CreateChatRequest
import dev.creso.edit.api.ProfileOption
import dev.creso.edit.api.ProviderOption
import dev.creso.edit.api.Thinking
import dev.creso.edit.api.ThinkingLevel
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

@OptIn(ExperimentalCoroutinesApi::class)
class NewChatFormTest {
    private val claude = ProviderOption(
        "claude", "Claude Code", true, listOf(ProfileOption(null, "Default"), ProfileOption("work", "Work")), "opus",
    )
    private val codex = ProviderOption("codex", "Codex", true)
    private val providers = listOf(claude, codex, ProviderOption("pi", "Pi", installed = false))
    private val high = ThinkingLevel("effort", "high", "High")
    private val store = MemoryStore()
    private val computer = FakeComputer("desk").apply {
        tokens.add("t")
        answers["GET /api/v1/workspaces/w1/providers/claude/models"] = ApiResponse(
            200,
            """{"models":[{"id":"opus","label":"Opus","thinking":[{"option":"effort","value":"low","label":"Low"},
                {"option":"effort","value":"high","label":"High"}]},{"id":"haiku","label":"Haiku"}],
                "preferred_model":"opus","preferred_thinking":{"option":"effort","value":"low"}}""",
        )
    }

    private fun TestScope.form() =
        NewChatForm("w1", providers, CompanionApi(computer.transport("t"), UnconfinedTestDispatcher(testScheduler)), store)

    @Test
    fun itStartsWithTheComputersPreferences() = runTest {
        val form = form()
        assertEquals(listOf("claude", "codex"), form.providers.map { it.provider })
        assertEquals("opus", form.model)
        form.loadModels()
        assertEquals("low", form.level?.value)
        form.message = "  Hi "
        assertEquals(CreateChatRequest("claude", null, "opus", "Hi", Thinking("effort", "low")), form.request())
    }

    @Test
    fun theLastChoicesComeBack() = runTest {
        form().apply {
            loadModels()
            profile = profiles.last()
            pickLevel(high)
            remember()
        }
        val next = form()
        assertEquals("Work", next.profile?.label)
        next.loadModels()
        assertEquals("opus" to high, next.model to next.level)
        next.pickModel("haiku")
        assertNull(next.level, "this model has no levels")
    }

    @Test
    fun eachProviderRemembersItsOwn() = runTest {
        form().apply {
            loadModels()
            pickModel("haiku")
            remember()
            pickProvider(codex)
            remember()
        }
        val next = form()
        assertEquals("codex", next.provider?.provider)
        next.pickProvider(claude)
        next.loadModels()
        assertEquals("haiku", next.model)
    }

    @Test
    fun withoutTheListTheDefaultStaysUsable() = runTest {
        computer.reachable = false
        val form = form()
        form.loadModels()
        assertEquals(listOf("opus"), form.models.map { it.id })
        assertEquals("opus", form.request()?.modelId)
        assertEquals(emptyList<ApiRequest>(), computer.requests)
    }
}
