package dev.creso.edit.logic

import dev.creso.edit.api.AccountOption
import dev.creso.edit.api.ApiKeyChoice
import dev.creso.edit.api.ChatHead
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.ProviderChoice
import dev.creso.edit.api.SwitchAccountRequest
import dev.creso.edit.api.SwitchOptions
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class ChatSwitchTest {
    private val options = SwitchOptions(
        accounts = listOf(AccountOption("work", "Work", current = true), AccountOption("home", "Home")),
        apiKey = ApiKeyChoice(keyLabel = "API key (none stored)"),
        providers = listOf(ProviderChoice("codex", "Codex")),
        canSwitch = true,
    )
    private val onKey = options.copy(apiKey = ApiKeyChoice(usesApiKey = true, keyLabel = "API key"))
    private val summary = ChatSummary("c", "w", providerLabel = "Claude Code", profileLabel = "Default")
    private val head = ChatHead(summary, switch = options)

    @Test
    fun archivedChatsAndOlderComputersShowNoControls() {
        assertEquals(options, ChatSwitch.options(head))
        assertNull(ChatSwitch.options(head.copy(summary = summary.copy(archived = true))))
        assertNull(ChatSwitch.options(head.copy(switch = null)))
    }

    @Test
    fun theAccountIsNamedWithItsApiKey() {
        assertEquals("Work", ChatSwitch.accountLabel(head))
        assertEquals("Work · API key", ChatSwitch.accountLabel(head.copy(switch = onKey)))
        assertEquals("Default", ChatSwitch.accountLabel(head.copy(switch = null)))
    }

    @Test
    fun accountRowsMarkTheCurrentChoiceAndOnlySendChanges() {
        val rows = ChatSwitch.accountRows(options)
        assertEquals(listOf("Work", "Home", "Account sign-in", "API key (none stored)"), rows.map { it.label })
        assertEquals(listOf(true, false, true, false), rows.map { it.current })
        assertEquals(listOf(true, true, true, false), rows.map { it.enabled })
        assertEquals(
            listOf(null, SwitchAccountRequest("home"), null, SwitchAccountRequest(useApiKey = true)),
            rows.map { it.request },
        )
        val (signIn, key) = ChatSwitch.accountRows(onKey).takeLast(2)
        assertEquals(SwitchAccountRequest(useApiKey = false), signIn.request)
        assertTrue(key.enabled && key.current)
    }

    @Test
    fun withoutAccountsOrKeyThereIsNoChoice() {
        assertTrue(ChatSwitch.hasAccountChoice(options))
        assertFalse(ChatSwitch.hasAccountChoice(SwitchOptions()))
    }
}
