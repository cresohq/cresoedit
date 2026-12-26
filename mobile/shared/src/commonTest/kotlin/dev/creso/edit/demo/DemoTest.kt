package dev.creso.edit.demo

import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.PlanDecision
import dev.creso.edit.api.RunState
import dev.creso.edit.live.ChatRef
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.HomeTab
import dev.creso.edit.session.NewChatForm
import dev.creso.edit.session.TestApp
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import kotlinx.datetime.LocalTime
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The demo runs through the same code as a real computer. */
@OptIn(ExperimentalCoroutinesApi::class)
class DemoTest {
    private fun test(block: suspend TestScope.(TestApp) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        phone.app.openDemo()
        advanceTimeBy(1_000)
        block(phone)
    }

    private fun TestScope.openWith(phone: TestApp, wanted: (ChatSummary) -> Boolean) {
        val chat = phone.session.chats.values.flatMap { it.active }.first(wanted)
        phone.session.openChat(ChatRef(chat.workspaceId, chat.chatId))
        advanceTimeBy(1_000)
    }

    @Test
    fun everyTabHasSomethingToShow() = test { phone ->
        val session = phone.session
        val home = assertNotNull(session.selectedWorkspace)
        assertTrue(assertNotNull(session.chats[home]).let { it.active.isNotEmpty() && it.archived.isNotEmpty() })
        assertTrue(assertNotNull(session.git[home]).unstaged.isNotEmpty())
        assertTrue(assertNotNull(session.routines[home]).isNotEmpty())
        assertNotNull(session.pilot[home])
        assertTrue(session.api.accountUsage().isNotEmpty())
        assertTrue(session.api.themes().isNotEmpty())
    }

    @Test
    fun aPermissionIsAnsweredAndTheReplyStreams() = test { phone ->
        openWith(phone) { it.hasPendingPermission }
        val chat = assertNotNull(phone.session.openChat)
        val request = assertNotNull(chat.detail?.head?.pendingPermission)
        val before = assertNotNull(chat.detail).messages.size
        assertTrue(ChatActions(phone.session).answerPermission(chat.ref, request.requestId, request.options.first().optionId))
        advanceTimeBy(900)
        assertNull(chat.detail?.head?.pendingPermission)
        assertEquals(true, chat.detail?.messages?.last()?.isStreaming)
        advanceTimeBy(10_000)
        assertEquals(before + 1, chat.detail?.messages?.size)
        assertEquals(RunState.Idle, chat.detail?.summary?.runState)
    }

    @Test
    fun aPlanIsApproved() = test { phone ->
        openWith(phone) { it.hasPendingPlan }
        val chat = assertNotNull(phone.session.openChat)
        val plan = assertNotNull(chat.detail?.head?.pendingPlan)
        ChatActions(phone.session).answerPlan(chat.ref, plan.requestId, true)
        advanceTimeBy(10_000)
        assertNull(chat.detail?.head?.pendingPlan)
        assertEquals(PlanDecision.Accepted, chat.detail?.messages?.firstNotNullOf { it.plan }?.decision)
    }

    @Test
    fun aSecondMessageWaitsForTheFirst() = test { phone ->
        openWith(phone) { it.runState == RunState.Idle && !it.needsApproval }
        val chat = assertNotNull(phone.session.openChat)
        val actions = ChatActions(phone.session)
        val before = assertNotNull(chat.detail).messages.size
        for (text in listOf("First", "Second")) {
            chat.composer.edit(text, phone.clock.now())
            actions.send(chat) { error("no question") }
            advanceTimeBy(200)
        }
        assertEquals(listOf("Second"), chat.detail?.head?.queueItems?.map { it.text })
        advanceTimeBy(30_000)
        assertEquals(before + 4, chat.detail?.messages?.size)

        chat.composer.edit("Later", phone.clock.now())
        chat.composer.planTime = LocalTime(23, 0)
        actions.send(chat) { error("no question") }
        advanceTimeBy(1_000)
        assertEquals("Later", chat.detail?.head?.scheduledItems?.last()?.text)
    }

    @Test
    fun aNewChatOpensItself() = test { phone ->
        val session = phone.session
        val home = assertNotNull(session.selectedWorkspace)
        val form = NewChatForm(home, assertNotNull(session.chats[home]).providers, session.api, phone.settings)
        form.loadModels()
        form.message = "Build me a boat"
        assertTrue(ChatActions(session).create(home, assertNotNull(form.request())))
        advanceTimeBy(10_000)
        assertEquals("Build me a boat", session.openChat?.detail?.messages?.first()?.text)
        assertEquals(HomeTab.Chats, session.tab)
    }
}
