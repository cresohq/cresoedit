package dev.creso.edit.demo

import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.PlanDecision
import dev.creso.edit.api.RunState
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.Repeat
import dev.creso.edit.logic.RoutineAction
import dev.creso.edit.logic.isFinishedReply
import dev.creso.edit.session.Suggestions
import dev.creso.edit.api.MessageRole
import dev.creso.edit.session.ChatActions
import dev.creso.edit.session.HomeTab
import dev.creso.edit.session.NewChatForm
import dev.creso.edit.session.RoutineActions
import dev.creso.edit.session.SearchState
import dev.creso.edit.session.TestApp
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import kotlinx.datetime.LocalTime
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertIs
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
    fun chatsAndTheArchiveAreSearched() = test { phone ->
        val search = phone.session.search
        fun found() = assertIs<SearchState.Found>(search.state).results.hits
        search.type("TESTS run")
        advanceTimeBy(1_000)
        val hit = found().single()
        assertEquals(Triple("readme", true, 1), Triple(hit.chatId, hit.archived, hit.messageIndex))
        assertEquals("…lains how to start the shop and [run] its [tests].", hit.snippet.joinToString("") { if (it.match) "[${it.text}]" else it.text })
        search.type("test")
        advanceTimeBy(1_000)
        assertEquals(listOf("upload" to false, "readme" to true), found().map { it.chatId to it.archived })
        search.type("flaky upload")
        advanceTimeBy(1_000)
        assertNull(found().single().messageIndex, "only the title matches")
        search.type("pixels")
        advanceTimeBy(1_000)
        assertEquals(emptyList(), found(), "the other project is not searched")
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
    fun aWholeReplyIsCopiedAndSharedAsMarkdown() = test { phone ->
        openWith(phone) { it.hasPendingPermission }
        val reply = assertNotNull(phone.session.openChat?.detail).messages.last { it.isFinishedReply }
        assertTrue(reply.thinking.isNotEmpty() && reply.toolCalls.isNotEmpty())
        phone.app.texts.copy(reply)
        phone.app.texts.share(reply)
        val text = assertNotNull(phone.clipboard.text)
        assertTrue(text.startsWith("The test waits") && "```ts\n" in text && text.endsWith("**50 times** to be sure."), text)
        assertEquals(text, phone.sharing.text)
    }

    @Test
    fun aMessageIsDictatedAndItsReplyIsRead() = test { phone ->
        openWith(phone) { !it.runState.isBusy }
        val chat = assertNotNull(phone.session.openChat)
        phone.app.dictation.start(phone.session, chat)
        advanceTimeBy(100)
        phone.dictationAudio.sounds.single().hear(10)
        phone.app.dictation.write(phone.session, chat) { ChatActions(phone.session).send(chat) {} }
        advanceTimeBy(1_000)
        assertContains(assertNotNull(chat.detail).messages.last { it.role == MessageRole.User }.text, "checkout test")
        assertTrue(phone.replyAudio.sounds.isEmpty())
        advanceTimeBy(20_000)
        assertTrue(phone.replyAudio.sounds.single().played.isNotEmpty())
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
    fun setupChangesAreChosenAndConfirmed() = test { phone ->
        val blog = phone.session.workspaces.first { it.setupCount == 1 }
        assertEquals(1, blog.waitingCount)
        phone.session.selectWorkspace(blog.id)
        advanceTimeBy(1_000)
        openWith(phone) { it.hasPendingSetup && it.needsApproval }
        val chat = assertNotNull(phone.session.openChat)
        assertNotNull(chat.setup).toggle(0)
        ChatActions(phone.session).answerSetup(chat, accepted = true)
        advanceTimeBy(10_000)
        assertNull(chat.setup)
        assertContains(assertNotNull(chat.detail).messages.last().text, "applied one change")
        assertEquals(0, phone.session.workspaces.first { it.id == blog.id }.waitingCount)
    }

    @Test
    fun aRejectedPlanShowsTheReason() = test { phone ->
        openWith(phone) { it.hasPendingPlan }
        val chat = assertNotNull(phone.session.openChat)
        chat.composer.startRejection(assertNotNull(chat.detail?.head?.rejectionReasonFor))
        val draft = assertNotNull(chat.composer.rejection)
        draft.text = "Two coupons per order"
        assertTrue(ChatActions(phone.session).rejectPlan(chat, draft))
        advanceTimeBy(10_000)
        val detail = assertNotNull(chat.detail)
        assertNull(detail.head.pendingPlan)
        assertNull(detail.head.rejectionReasonFor)
        assertEquals(PlanDecision.Rejected, detail.messages.firstNotNullOf { it.plan }.decision)
        assertEquals("Two coupons per order", detail.messages[detail.messages.size - 2].text)
        assertContains(detail.messages.last().text, "I change the plan")
        assertEquals("", chat.composer.text)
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
    fun filesAndSkillsGoWithAMessageThatWaits() = test { phone ->
        openWith(phone) { it.runState == RunState.Idle && !it.needsApproval }
        val chat = assertNotNull(phone.session.openChat)
        val actions = ChatActions(phone.session)
        val suggestions = Suggestions(phone.session, chat)
        suspend fun pick(typed: String, name: String) {
            chat.composer.edit(chat.composer.text + typed, phone.clock.now())
            suggestions.follow(suggestions.word)
            advanceTimeBy(1_000)
            suggestions.pick(suggestions.rows.first { name in it.toString() })
        }
        chat.composer.edit("First", phone.clock.now())
        actions.send(chat) { error("no question") }
        pick("/te", "tests")
        pick("for @photo", "menu photo.jpg")
        assertEquals("/tests for @menu photo.jpg ", chat.composer.text)
        actions.send(chat) { error("no question") }
        advanceTimeBy(200)
        assertEquals(2, chat.detail?.head?.queueItems?.single()?.attachmentCount)
        advanceTimeBy(30_000)
        val sent = assertNotNull(chat.detail).messages.last { it.role == MessageRole.User }
        assertEquals(listOf("menu photo.jpg", "tests"), sent.contextChips.map { it.label })
    }

    @Test
    fun aChatIsRenamed() = test { phone ->
        openWith(phone) { it.runState == RunState.Idle }
        val chat = assertNotNull(phone.session.openChat)
        assertNotNull(phone.session.maxChatTitle)
        ChatActions(phone.session).rename(chat.ref, "Cart rework")
        advanceTimeBy(1_000)
        assertEquals("Cart rework", chat.detail?.summary?.title)
        val answer = phone.session.api.workspaceChats(chat.ref.workspaceId)
        assertEquals("Cart rework", answer.active.first { it.chatId == chat.ref.chatId }.title)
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

    @Test
    fun aRoutineIsCreatedRunChangedAndDeleted() = test { phone ->
        val session = phone.session
        val home = assertNotNull(session.selectedWorkspace)
        val actions = RoutineActions(session)
        fun routine() = session.routines[home]?.find { it.name.startsWith("Triage") }

        actions.open(home, null)
        advanceTimeBy(1_000)
        val form = assertNotNull(session.routineForm)
        form.edit { copy(name = "Triage", prompt = "Look at new issues").pick(Repeat.Weekdays) }
        var asked = 0
        form.save { agree ->
            asked += 1
            agree()
        }
        advanceTimeBy(1_000)
        assertNull(session.routineForm)
        assertEquals(1, asked)
        val created = assertNotNull(routine())
        assertEquals("Every weekday at 09:00", created.schedule)
        assertNotNull(created.nextRunAt)

        actions.act(home, created.id, RoutineAction.Run)
        advanceTimeBy(1_000)
        assertEquals("running", routine()?.lastRun?.result)
        advanceTimeBy(10_000)
        assertEquals("done", routine()?.lastRun?.result)

        actions.act(home, created.id, RoutineAction.Pause)
        actions.act(home, created.id, RoutineAction.Edit)
        advanceTimeBy(1_000)
        val edit = assertNotNull(session.routineForm)
        assertEquals("Look at new issues", edit.draft?.prompt)
        edit.edit { copy(name = "Triage bugs") }
        edit.save { error("asked once") }
        advanceTimeBy(1_000)
        assertEquals("Triage bugs" to true, routine()?.let { it.name to it.paused })

        actions.act(home, created.id, RoutineAction.Delete)
        advanceTimeBy(1_000)
        assertNull(routine())
    }
}
