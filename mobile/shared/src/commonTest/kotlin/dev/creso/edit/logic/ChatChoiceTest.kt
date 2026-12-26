package dev.creso.edit.logic

import dev.creso.edit.api.CatalogModel
import dev.creso.edit.api.ConfigOption
import dev.creso.edit.api.ModelInfo
import dev.creso.edit.api.ProfileOption
import dev.creso.edit.api.ProviderModels
import dev.creso.edit.api.ProviderOption
import dev.creso.edit.api.Thinking
import dev.creso.edit.api.ThinkingLevel
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class ChatChoiceTest {
    private val low = ThinkingLevel("effort", "low", "Low")
    private val high = ThinkingLevel("effort", "high", "High")
    private val catalog = ProviderModels(
        models = listOf(CatalogModel("opus", "Opus", listOf(low, high)), CatalogModel("haiku", "Haiku")),
        defaultThinking = listOf(low),
    )

    @Test
    fun aRememberedProviderIsUsedWhileItIsInstalled() {
        val installed = listOf(ProviderOption("claude"), ProviderOption("codex"))
        assertEquals("codex", ChatChoice.provider(installed, NewChatChoice("codex"))?.provider)
        assertEquals("claude", ChatChoice.provider(installed, NewChatChoice("gone"))?.provider)
        assertNull(ChatChoice.provider(emptyList(), NewChatChoice()))
    }

    @Test
    fun aRememberedAccountThatIsGoneFallsBackToTheFirst() {
        val profiles = listOf(ProfileOption(null, "Default"), ProfileOption("work", "Work"))
        assertEquals("Work", ChatChoice.profile(profiles, RememberedChoice("work"))?.label)
        assertEquals("Default", ChatChoice.profile(profiles, RememberedChoice("gone"))?.label)
        assertEquals("Default", ChatChoice.profile(profiles, null)?.label)
    }

    @Test
    fun theModelIsRememberedElsePreferredElseTheDefault() {
        fun model(remembered: RememberedChoice?, preferred: String?) = ChatChoice.model(catalog, remembered, preferred)
        assertEquals("haiku", model(RememberedChoice(modelKnown = true, modelId = "haiku"), "opus"))
        assertEquals("opus", model(RememberedChoice(modelKnown = true, modelId = "gone"), "opus"))
        assertNull(model(RememberedChoice(modelKnown = true), "opus"), "Default was picked")
        assertNull(model(null, "gone"))
        assertEquals("gone", ChatChoice.model(null, RememberedChoice(modelKnown = true, modelId = "haiku"), "gone"))
    }

    @Test
    fun levelsBelongToTheModel() {
        assertEquals(listOf(low, high), ChatChoice.levels(catalog, "opus"))
        assertEquals(emptyList(), ChatChoice.levels(catalog, "haiku"))
        assertEquals(listOf(low), ChatChoice.levels(catalog, null))
        assertEquals(emptyList(), ChatChoice.levels(null, "opus"))
    }

    @Test
    fun theLevelIsRememberedElsePreferred() {
        val levels = listOf(low, high)
        val preferred = Thinking("effort", "low")
        val remembered = RememberedChoice(thinkingKnown = true, thinking = Thinking("other", "high"))
        assertEquals(high, ChatChoice.level(levels, remembered, preferred), "same value of another option")
        assertEquals(low, ChatChoice.level(levels, null, preferred))
        assertNull(ChatChoice.level(levels, RememberedChoice(thinkingKnown = true), preferred), "Default was picked")
        assertEquals(low, ChatChoice.level(listOf(low), remembered, preferred))
    }

    @Test
    fun aChatWithOnlyLevelsAndPermissionsReportedNothing() {
        val permission = ConfigOption("creso_permission")
        val effort = ConfigOption("effort", "thought_level")
        assertFalse(ChatChoice.reportsOptions(listOf(permission, effort), emptyList()))
        assertTrue(ChatChoice.reportsOptions(listOf(permission, ConfigOption("model", "model")), emptyList()))
        assertTrue(ChatChoice.reportsOptions(listOf(permission), listOf(ModelInfo("opus"))))
    }
}
