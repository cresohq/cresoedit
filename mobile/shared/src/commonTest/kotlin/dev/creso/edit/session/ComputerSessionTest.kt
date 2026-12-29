package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.live.ChatRef
import dev.creso.edit.live.json
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.platform.PickedImages
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.datetime.LocalTime
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.time.Instant

/** One connected computer: live updates, sending, and errors. */
@OptIn(ExperimentalCoroutinesApi::class)
class ComputerSessionTest {
    private val ref = ChatRef("w1", "c1")
    private val chatPath = "/api/v1/workspaces/w1/chats/c1"

    private class Desk(val phone: TestApp, val computer: FakeComputer) {
        val session get() = phone.session
        val actions = ChatActions(phone.session)
        val chat get() = assertNotNull(session.openChat)
        val texts get() = chat.detail?.messages?.map { it.text }
    }

    private fun test(block: suspend TestScope.(Desk) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        val computer = phone.paired("desk")
        block(Desk(phone, computer))
    }

    private fun TestScope.open(desk: Desk) {
        desk.session.openChat(ref)
        runCurrent()
    }

    private fun Desk.type(text: String) = chat.composer.edit(text, phone.clock.now())

    private fun append(watch: Int, seq: Int, text: String) =
        """{"type":"chat_delta","watch":$watch,"seq":$seq,"patch":{"o":{"messages":{"n":2,"l":[[1,{"o":{"text":{"a":"$text"}}}]]}}}}"""

    // Live updates

    @Test
    fun aReplyStreamsIntoTheOpenChat() = test { desk ->
        open(desk)
        assertEquals(listOf("hi", "Hel"), desk.texts)
        assertEquals(
            json("""{"type":"watch_chat","watch":1,"workspace_id":"w1","chat_id":"c1","base":"base-1"}"""),
            json(desk.computer.live.sent.last()),
        )
        val question = desk.chat.detail?.messages?.first()
        desk.computer.emit(append(1, 1, "lo"))
        runCurrent()
        assertEquals(listOf("hi", "Hello"), desk.texts)
        assertSame(question, desk.chat.detail?.messages?.first(), "only the changed message is drawn again")
    }

    @Test
    fun aChatThatCannotBeReloadedIsStillFollowed() = test { desk ->
        open(desk)
        desk.computer.answers["GET $chatPath?live=1"] = ApiResponse(503, """{"error":"busy"}""")
        desk.computer.live.drop()
        advanceTimeBy(5_000)
        val watch = json(desk.computer.live.sent.last()).jsonObject
        assertEquals("\"watch_chat\"", watch["type"].toString())
        assertFalse("base" in watch, "the computer sends the whole chat")
        assertEquals(listOf("hi", "Hel"), desk.texts)
    }

    @Test
    fun aMissedUpdateLoadsTheWholeChatAgain() = test { desk ->
        open(desk)
        desk.computer.emit("""{"type":"chat_delta","watch":1,"seq":1,"patch":{"o":{"messages":{"n":9,"l":[]}}}}""")
        runCurrent()
        val again = json(desk.computer.live.sent.last()).jsonObject
        assertEquals("2", again["watch"].toString())
        assertFalse("base" in again)
        val whole = json(desk.computer.chat()).jsonObject.let { JsonObject(it - "live_base") }
        desk.computer.emit("""{"type":"chat_delta","watch":2,"seq":1,"patch":{"v":$whole}}""")
        runCurrent()
        assertEquals(listOf("hi", "Hel"), desk.texts)
    }

    @Test
    fun afterAReconnectTheChatCatchesUp() = test { desk ->
        open(desk)
        desk.computer.chatText = "Hello again"
        desk.computer.live.drop()
        advanceTimeBy(1_100)
        assertEquals(listOf("hi", "Hello again"), desk.texts)
        assertEquals("watch_chat", json(desk.computer.live.sent.last()).jsonObject["type"].toString().trim('"'))
    }

    @Test
    fun aResyncLoadsEverythingOnScreenAgain() = test { desk ->
        open(desk)
        desk.computer.requests.clear()
        desk.computer.emit("""{"type":"resync","chat_deltas":true,"workspaces":[{"id":"w1","name":"renamed"}]}""")
        runCurrent()
        assertEquals("renamed", desk.session.workspaces.single().name)
        val paths = desk.computer.requests.map { it.path }.toSet()
        val expected = setOf("/api/v1/me", "/api/v1/workspaces/w1/chats", "/api/v1/workspaces/w1/git", "$chatPath?live=1")
        assertTrue(paths.containsAll(expected), "$paths")
    }

    @Test
    fun aComputerWithoutDifferencesSendsWholeChats() = test { desk ->
        desk.computer.emit("""{"type":"resync","workspaces":${desk.computer.workspaces}}""")
        runCurrent()
        open(desk)
        assertFalse(desk.computer.live.sent.any { "watch_chat" in it })
        desk.computer.chatText = "Whole"
        desk.computer.emit("""{"type":"chat_updated","workspace_id":"w1","chat":${desk.computer.chat()}}""")
        runCurrent()
        assertEquals(listOf("hi", "Whole"), desk.texts)
    }

    @Test
    fun eventsThisAppDoesNotKnowAreIgnored() = test { desk ->
        for (event in listOf("""{"type":"from_the_future"}""", "[]", "nonsense", """{"type":"git_updated"}""")) {
            desk.computer.emit(event)
        }
        desk.computer.emit("""{"type":"git_updated","workspace_id":"w1","git":{"is_repo":true,"branch":"next"}}""")
        runCurrent()
        assertEquals("next", desk.session.git["w1"]?.branch)
    }

    @Test
    fun listsFollowTheComputer() = test { desk ->
        val row = desk.computer.summary(chat = "c2", more = ""","has_pending_plan":true""")
        desk.computer.emit("""{"type":"workspace_chats_changed","workspace_id":"w1","active":[$row]}""")
        desk.computer.emit("""{"type":"routines_updated","workspace_id":"w1","routines":[{"id":"r","name":"Nightly"}]}""")
        desk.computer.emit("""{"type":"host_settings_updated","allow_approvals":false,"planned_messages":true}""")
        runCurrent()
        val chat = assertNotNull(desk.session.chats["w1"]).active.single()
        assertTrue(chat.needsApproval)
        assertFalse(desk.session.allowsApprovals)
        assertEquals("Nightly", desk.session.routines["w1"]?.single()?.name)

        desk.session.selectTab(HomeTab.Routines)
        desk.computer.emit("""{"type":"routines_updated","workspace_id":"w1","routines":null}""")
        runCurrent()
        assertEquals(HomeTab.Chats, desk.session.tab, "a tab that is gone is left")
    }

    @Test
    fun newsOfOtherChatsAreShownAndOpenThem() = test { desk ->
        open(desk)
        fun hint(chat: String, kind: String) =
            """{"type":"notification_hint","workspace_id":"w1","workspace_name":"shop","chat_id":"$chat",
                "chat_title":"T","kind":"$kind","message":"Done"}"""
        desk.computer.emit(hint("c1", "finished"))
        runCurrent()
        assertEquals(emptyList(), desk.phone.toasts(), "the open chat shows it itself")
        desk.computer.emit(hint("c2", "finished"))
        runCurrent()
        val toast = desk.phone.app.toasts.items.single()
        assertEquals("shop · T: Done", toast.text)
        assertNotNull(toast.action).invoke()
        assertEquals("c2", desk.session.openChat?.ref?.chatId)
    }

    // Sending

    @Test
    fun aLostAnswerIsRepeatedWithTheSameId() = test { desk ->
        open(desk)
        desk.computer.lostAnswers["POST $chatPath/prompt"] = 2
        desk.type("Hello")
        desk.actions.send(desk.chat) { error("no question") }
        assertEquals("", desk.chat.composer.text)
        assertEquals(1, desk.chat.composer.unconfirmed)
        advanceTimeBy(5_000)
        assertEquals(0, desk.chat.composer.unconfirmed)
        val bodies = desk.computer.requestsTo("$chatPath/prompt").map { assertNotNull(it.body).jsonObject }
        assertEquals(3, bodies.size)
        assertEquals(1, bodies.map { it["request_id"] }.toSet().size)
        assertEquals("\"Hello\"", bodies.first()["prompt"].toString())
        assertEquals(emptyList(), desk.phone.toasts())
    }

    @Test
    fun picturesAreAttachedOrRefusedWithAReason() = test { desk ->
        open(desk)
        val photo = AttachedImage("image/png", byteArrayOf(1))
        desk.actions.attach(desk.chat) { PickedImages(listOf(photo), "An image could not be read.") }
        assertEquals(listOf(photo), desk.chat.composer.images.toList())
        desk.actions.attach(desk.chat) { PickedImages(List(6) { photo }) }
        assertEquals(1, desk.chat.composer.images.size)
        assertEquals(listOf("An image could not be read.", "Attach at most 6 images to one message."), desk.phone.toasts())
    }

    @Test
    fun picturesAreNotEvenReadForAnAgentThatTakesNone() = test { desk ->
        desk.computer.chatDetails = """, "supports_images": false"""
        open(desk)
        desk.actions.attach(desk.chat) { error("read") }
        assertEquals(emptyList(), desk.chat.composer.images.toList())
        assertEquals(listOf("This agent does not accept images."), desk.phone.toasts())
    }

    @Test
    fun aMessageThatWasNotSentComesBack() = test { desk ->
        open(desk)
        desk.computer.reachable = false
        desk.type("Hello out there")
        val photo = AttachedImage("image/png", byteArrayOf(1))
        desk.chat.composer.attach(listOf(photo))
        desk.actions.send(desk.chat) { error("no question") }
        advanceTimeBy(5_000)
        assertEquals("Hello out there", desk.chat.composer.text)
        assertEquals(listOf(photo), desk.chat.composer.images.toList())
        assertContains(desk.phone.toasts().single(), "Check the chat before you send it again")
    }

    @Test
    fun aMessageThatWasNotSentComesBackBeforeTheNextOne() = test { desk ->
        open(desk)
        desk.computer.reachable = false
        desk.type("The first message")
        desk.actions.send(desk.chat) { error("no question") }
        desk.type("The second one")
        advanceTimeBy(5_000)
        assertEquals("The first message\n\nThe second one", desk.chat.composer.text)
    }

    @Test
    fun aMessageThatCouldNotBePlannedWaitsInItsChat() = test { desk ->
        open(desk)
        desk.computer.answers["POST $chatPath/scheduled"] = ApiResponse(500, """{"error":"Not now"}""")
        desk.type("Do this tonight")
        desk.chat.composer.planTime = LocalTime(20, 0)
        desk.actions.send(desk.chat) { error("no question") }
        desk.session.closeChat()
        runCurrent()
        open(desk)
        assertEquals("Do this tonight", desk.chat.composer.text)
    }

    @Test
    fun withoutPlannedMessagesAPickedTimeDoesNotCount() = test { desk ->
        open(desk)
        desk.chat.composer.planTime = LocalTime(20, 0)
        assertEquals(LocalTime(20, 0), desk.session.planTime(desk.chat.composer))
        desk.computer.emit("""{"type":"host_settings_updated","allow_approvals":true,"planned_messages":false}""")
        runCurrent()
        assertNull(desk.session.planTime(desk.chat.composer))
        desk.type("Hello")
        desk.actions.send(desk.chat) { error("no question") }
        runCurrent()
        assertEquals(1, desk.computer.requestsTo("$chatPath/prompt").size)
    }

    @Test
    fun aRefusedMessageComesBackWithTheReason() = test { desk ->
        open(desk)
        desk.computer.answers["POST $chatPath/prompt"] = ApiResponse(409, """{"error":"The project window is closed"}""")
        desk.type("Please try the release build again")
        desk.actions.send(desk.chat) { error("no question") }
        runCurrent()
        assertEquals(1, desk.computer.requestsTo("$chatPath/prompt").size)
        assertEquals(listOf("The project window is closed"), desk.phone.toasts())
        desk.computer.answers.clear()
        desk.actions.send(desk.chat) { error("a refused message was never sent") }
        runCurrent()
        assertEquals("", desk.chat.composer.text)
    }

    @Test
    fun sendingTheSameAgainAsksFirst() = test { desk ->
        open(desk)
        val text = "Please run all of the tests again and fix what fails"
        desk.type(text)
        desk.actions.send(desk.chat) { error("no question") }
        runCurrent()
        // Dictation writes the message back into the field: it is dropped.
        desk.type(text)
        assertEquals("", desk.chat.composer.text)
        desk.type(text)
        assertEquals(text, desk.chat.composer.text)
        var confirm: (() -> Unit)? = null
        desk.actions.send(desk.chat) { confirm = it }
        assertEquals(1, desk.computer.requestsTo("$chatPath/prompt").size)
        assertNotNull(confirm).invoke()
        runCurrent()
        assertEquals(2, desk.computer.requestsTo("$chatPath/prompt").size)
    }

    @Test
    fun aMessageIsStillSentAfterSwitchingToAnotherComputer() = test { desk ->
        open(desk)
        desk.computer.lostAnswers["POST $chatPath/prompt"] = 1
        desk.type("Hello")
        desk.actions.send(desk.chat) { error("no question") }
        desk.phone.paired("laptop")
        advanceTimeBy(5_000)
        assertEquals(2, desk.computer.requestsTo("$chatPath/prompt").size)
    }

    @Test
    fun aPlannedMessageCarriesItsTime() = test { desk ->
        open(desk)
        desk.type("Later")
        desk.chat.composer.planTime = LocalTime(18, 0)
        desk.actions.send(desk.chat) { error("no question") }
        runCurrent()
        val at = Instant.parse("2026-12-20T17:00:00Z").epochSeconds
        assertEquals(json("""{"text":"Later","send_at_secs":$at}"""), desk.computer.requestsTo("$chatPath/scheduled").single().body)
        assertEquals(listOf("Planned for Today 18:00"), desk.phone.toasts())
        assertNull(desk.chat.composer.planTime)
    }

    @Test
    fun aQueuedMessageGoesAwayAtOnceAndIsSentOnlyOnce() = test { desk ->
        open(desk)
        val queue = ""","queue_items":[{"id":7,"text":"a"},{"id":8,"text":"b"}]"""
        desk.computer.emit("""{"type":"chat_updated","workspace_id":"w1","chat":${desk.computer.chat(more = queue)}}""")
        runCurrent()
        desk.actions.removeQueued(desk.chat, 7)
        runCurrent()
        assertEquals(listOf(8L), desk.chat.detail?.head?.queueItems?.map { it.id })
        assertNull(desk.actions.editQueued(desk.chat, 8, "b", "c"))
        assertEquals("c", desk.chat.detail?.head?.queueItems?.single()?.text)
        assertEquals(json("""{"original_text":"b","text":"c"}"""), desk.computer.requestsTo("$chatPath/queue/8").single().body)
    }

    // Errors

    @Test
    fun aChatThatIsGoneIsClosed() = test { desk ->
        desk.computer.answers["GET $chatPath?live=1"] = ApiResponse(404, """{"error":"Chat not found"}""")
        open(desk)
        assertNull(desk.session.openChat)
        assertEquals(listOf("Chat not found"), desk.phone.toasts())
    }

    @Test
    fun aChatThatCannotBeLoadedOffersARetry() = test { desk ->
        desk.computer.answers["GET $chatPath?live=1"] = ApiResponse(503, """{"error":"CresoEdit is busy"}""")
        open(desk)
        assertEquals("CresoEdit is busy", desk.chat.loadError)
        desk.computer.answers.clear()
        desk.session.retryChat()
        runCurrent()
        assertEquals(listOf("hi", "Hel"), desk.texts)
        assertNull(desk.chat.loadError)
    }

    @Test
    fun aRefusedApprovalSaysWhy() = test { desk ->
        open(desk)
        desk.computer.answers["POST $chatPath/permission"] = ApiResponse(403, """{"error":"Approvals are turned off"}""")
        assertFalse(desk.actions.answerPermission(ref, "r", "allow"))
        assertEquals(listOf("Approvals are turned off"), desk.phone.toasts())
        desk.computer.answers.clear()
        assertTrue(desk.actions.answerPermission(ref, "r", "allow"))
        assertEquals(
            json("""{"request_id":"r","option_id":"allow"}"""),
            desk.computer.requestsTo("$chatPath/permission").last().body,
        )
    }

    @Test
    fun anArchivedChatLeavesTheListAndCanComeBack() = test { desk ->
        val chat = assertNotNull(desk.session.chats["w1"]).active.single()
        desk.actions.archive(chat)
        assertEquals(emptyList(), desk.session.chats["w1"]?.active)
        runCurrent()
        val toast = desk.phone.app.toasts.items.single()
        assertContains(toast.text, "Tap to undo")
        assertNotNull(toast.action).invoke()
        runCurrent()
        assertEquals(1, desk.computer.requestsTo("$chatPath/restore").size)
        assertEquals(1, desk.session.chats["w1"]?.active?.size)
    }

    @Test
    fun aMarkThatFailedIsTakenBack() = test { desk ->
        desk.computer.answers["POST $chatPath/mark"] = ApiResponse(500, "")
        desk.actions.setMarked(ref, true)
        runCurrent()
        assertEquals(false, desk.session.chats["w1"]?.active?.single()?.marked)
        assertEquals(listOf("Request failed (500)"), desk.phone.toasts())
    }

    private fun Desk.titles() = session.chats["w1"]?.active?.single()?.title to chat.summary?.title

    @Test
    fun aNewTitleShowsAtOnceInTheListAndTheOpenChat() = test { desk ->
        open(desk)
        desk.actions.rename(ref, "Cart rework")
        assertEquals("Cart rework" to "Cart rework", desk.titles())
        runCurrent()
        assertEquals(json("""{"title":"Cart rework"}"""), desk.computer.requestsTo("$chatPath/title").single().body)
        assertEquals("Cart rework" to "Cart rework", desk.titles())
        assertEquals(emptyList(), desk.phone.toasts())
    }

    @Test
    fun aChatThatStillLoadsIsRenamedToo() = test { desk ->
        desk.computer.answerMillis = 1_000
        desk.session.openChat(ref)
        assertNull(desk.chat.detail)
        desk.actions.rename(ref, "Cart rework")
        assertEquals("Cart rework" to "Cart rework", desk.titles())
    }

    @Test
    fun aTitleThatDidNotArriveIsTakenBack() = test { desk ->
        open(desk)
        val before = desk.titles()
        desk.computer.reachable = false
        desk.actions.rename(ref, "Cart rework")
        assertEquals("Cart rework" to "Cart rework", desk.titles())
        runCurrent()
        assertEquals(before, desk.titles())
        assertEquals(1, desk.phone.toasts().size)
    }

    @Test
    fun aFailedRenameLeavesANewerTitleAlone() = test { desk ->
        open(desk)
        desk.computer.reachable = false
        desk.actions.rename(ref, "Mine")
        desk.session.showSummary(ref) { it.copy(title = "From the computer") }
        runCurrent()
        assertEquals("From the computer" to "From the computer", desk.titles())
    }

    @Test
    fun anOlderComputerOffersNoRenaming() = test { desk ->
        assertNotNull(desk.session.me)
        assertNull(desk.session.maxChatTitle)
    }

    @Test
    fun aRevokedTokenEndsTheSession() = test { desk ->
        open(desk)
        desk.computer.tokens.clear()
        desk.type("Hello")
        desk.actions.send(desk.chat) { error("no question") }
        runCurrent()
        assertEquals(ComputerStatus.Revoked, desk.phone.app.status(assertNotNull(desk.phone.app.selected)))
    }
}
