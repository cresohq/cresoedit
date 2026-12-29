package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.api.ChatSummary
import dev.creso.edit.api.CreateChatRequest
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.ImageLimits
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** What other apps share, on its way into the message field of a chat. */
@OptIn(ExperimentalCoroutinesApi::class)
class IncomingSharesTest {
    private val ref = ChatRef("w1", "c1")
    private val chatPath = "GET /api/v1/workspaces/w1/chats/c1?live=1"
    private val createPath = "/api/v1/workspaces/w1/chats"
    private val photo = AttachedImage("image/png", byteArrayOf(1))

    private fun test(block: suspend TestScope.(TestApp, FakeComputer) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        block(phone, phone.paired("desk"))
    }

    private fun pictures(count: Int, image: AttachedImage? = photo) = List(count) { suspend { image } }

    private val TestApp.incoming get() = app.incoming
    private val TestApp.composer get() = session.composer(ref)

    private suspend fun TestApp.pick(): Boolean = incoming.fits(session, ref) && incoming.deliver(session, ref)

    @Test
    fun theContentFollowsTheDraftAndNothingIsSent() = test { phone, desk ->
        phone.composer.edit("My draft", phone.clock.now())
        phone.composer.attach(listOf(photo))
        phone.incoming.receive(" https://example.com \n", pictures(2))
        runCurrent()
        assertTrue(phone.pick())
        runCurrent()
        assertEquals(ref, phone.session.openChat?.ref)
        assertEquals("My draft\n\nhttps://example.com", phone.composer.text)
        assertEquals(3, phone.composer.images.size)
        assertNull(phone.incoming.current)
        assertFalse(phone.incoming.deliver(phone.session, ref), "it is delivered once")
        assertTrue(desk.requests.none { it.method == "POST" && "/chats/" in it.path })
    }

    @Test
    fun aChatThatCannotTakeItLeavesTheContent() = test { phone, desk ->
        phone.incoming.receive("Look", pictures(2))
        runCurrent()
        val shared = assertNotNull(phone.incoming.current)
        val archived = """{"summary":${desk.summary(more = ""","archived":true""")},"messages":[]}"""
        val cases = listOf(
            ApiResponse(200, desk.chat(more = ""","supports_images":false""")) to IncomingShares.NO_IMAGES,
            ApiResponse(200, archived) to IncomingShares.ARCHIVED,
            ApiResponse(404, """{"error":"Chat not found"}""") to "Chat not found",
        )
        for ((answer, problem) in cases) {
            desk.answers[chatPath] = answer
            assertFalse(phone.pick(), problem)
            assertEquals(problem, shared.problem)
        }
        desk.answers.clear()
        desk.reachable = false
        assertFalse(phone.pick())
        assertContains(shared.problem.orEmpty(), "No answer")
        desk.reachable = true

        phone.composer.attach(List(5) { photo })
        assertFalse(phone.pick())
        assertContains(shared.problem.orEmpty(), "at most 6 images")
        assertEquals("" to 5, phone.composer.text to phone.composer.images.size)
        assertNull(phone.session.openChat)

        assertEquals("Look" to 2, shared.text to shared.images.size)
        phone.composer.images.clear()
        assertTrue(phone.pick())
        assertEquals("Look" to 2, phone.composer.text to phone.composer.images.size)
    }

    @Test
    fun withoutTheImagesTheTextStillFits() = test { phone, desk ->
        desk.answers[chatPath] = ApiResponse(200, desk.chat(more = ""","supports_images":false"""))
        phone.incoming.receive("Look", pictures(1))
        runCurrent()
        assertFalse(phone.pick())
        phone.incoming.remove(photo)
        assertNull(phone.incoming.current?.problem)
        assertTrue(phone.pick())
        assertEquals("Look", phone.composer.text)
    }

    /** The computer lists [chat] next to the one it has. */
    private fun FakeComputer.lists(chat: String) =
        emit("""{"type":"workspace_chats_changed","workspace_id":"w1","active":[${summary()},$chat]}""")

    @Test
    fun aNewChatGetsTheContentWhenItOpens() = test { phone, desk ->
        phone.incoming.receive("Look", pictures(1))
        runCurrent()
        var created = 0
        val request = CreateChatRequest("claude", initialPrompt = "must not be sent")
        phone.incoming.startChat(phone.session, "w1", request) { created += 1 }
        runCurrent()
        assertEquals(1, created)
        val body = desk.requestsTo(createPath).single { it.method == "POST" }.body.toString()
        assertFalse("must not be sent" in body)
        assertEquals(true, phone.incoming.current?.isStarting)
        // Somebody else restores a chat and starts one with another agent first.
        desk.lists("""{"chat_id":"x1","workspace_id":"w1","provider":"claude","message_count":4}""")
        desk.lists("""{"chat_id":"x2","workspace_id":"w1","provider":"codex"}""")
        runCurrent()
        assertNull(phone.session.openChat)
        desk.lists(NEW_CHAT)
        runCurrent()
        val composer = phone.session.composer(ChatRef("w1", "c2"))
        assertEquals("c2", phone.session.openChat?.ref?.chatId)
        assertEquals("Look" to 1, composer.text to composer.images.size)
        assertNull(phone.incoming.current)
        advanceTimeBy(IncomingShares.OPENS_WITHIN.inWholeMilliseconds + 1)
        assertNull(phone.incoming.current)
    }

    @Test
    fun aNewChatThatDoesNotOpenLeavesTheContent() = test { phone, desk ->
        phone.incoming.receive("Look")
        runCurrent()
        val shared = assertNotNull(phone.incoming.current)
        desk.answers["POST $createPath"] = ApiResponse(400, """{"error":"Agent is not installed"}""")
        phone.incoming.startChat(phone.session, "w1", CreateChatRequest("claude")) { error("not created") }
        runCurrent()
        assertFalse(shared.isStarting)
        assertEquals(listOf("Agent is not installed"), phone.toasts())

        desk.answers.clear()
        phone.incoming.startChat(phone.session, "w1", CreateChatRequest("claude")) {}
        advanceTimeBy(IncomingShares.OPENS_WITHIN.inWholeMilliseconds + 1)
        assertFalse(shared.isStarting)
        assertEquals("Look" to IncomingShares.NOT_OPENED, shared.text to shared.problem)
        assertNull(phone.session.openNextChat, "a chat somebody else starts later stays closed")
    }

    @Test
    fun aNewChatThatAcceptsNoImagesLeavesTheContent() = test { phone, desk ->
        desk.answers["GET $createPath/c2?live=1"] = ApiResponse(200, desk.chat(more = ""","supports_images":false"""))
        phone.incoming.receive("Look", pictures(1))
        runCurrent()
        phone.incoming.startChat(phone.session, "w1", CreateChatRequest("claude")) {}
        desk.lists(NEW_CHAT)
        runCurrent()
        val shared = assertNotNull(phone.incoming.current)
        assertEquals(Triple("Look", 1, IncomingShares.NO_IMAGES), Triple(shared.text, shared.images.size, shared.problem))
        assertFalse(shared.isStarting)
        assertTrue(phone.session.composer(ChatRef("w1", "c2")).isEmpty)
    }

    @Test
    fun noChatIsStartedForImagesThatAreTooLarge() = test { phone, desk ->
        val large = AttachedImage("image/png", ByteArray(ImageLimits.MAX_BYTES - 1))
        phone.incoming.receive("", pictures(3, large))
        runCurrent()
        phone.incoming.startChat(phone.session, "w1", CreateChatRequest("claude")) {}
        runCurrent()
        assertContains(phone.incoming.current?.problem.orEmpty(), "too large together")
        assertTrue(desk.requests.none { it.method == "POST" && it.path == createPath })
    }

    @Test
    fun cancellingWhileAChatStartsDoesNotOpenALaterOne() = test { phone, desk ->
        phone.incoming.receive("Look")
        phone.incoming.startChat(phone.session, "w1", CreateChatRequest("claude")) {}
        runCurrent()
        phone.incoming.cancel()
        advanceTimeBy(IncomingShares.OPENS_WITHIN.inWholeMilliseconds + 1)
        desk.lists(NEW_CHAT)
        runCurrent()
        assertNull(phone.session.openChat)
    }

    @Test
    fun whatCannotBeUsedIsSaid() = test { phone, _ ->
        val long = "x".repeat(IncomingShares.MAX_TEXT + 1)
        val cases = listOf(
            Triple("", emptyList(), IncomingShares.NOTHING),
            Triple(" \n", emptyList(), IncomingShares.NOTHING),
            Triple("", pictures(2, null), ImageLimits.UNREADABLE),
            Triple(long, emptyList(), IncomingShares.TEXT_TOO_LONG),
        )
        for ((text, images, problem) in cases) {
            phone.app.toasts.items.clear()
            phone.incoming.receive(text, images)
            runCurrent()
            assertEquals(listOf(problem), phone.toasts())
            assertNull(phone.incoming.current, problem)
        }

        phone.incoming.receive(long, pictures(1, null) + pictures(1) + pictures(5_000, null))
        runCurrent()
        val shared = assertNotNull(phone.incoming.current)
        assertEquals("" to 1, shared.text to shared.images.size)
        for (problem in listOf(IncomingShares.TEXT_TOO_LONG, ImageLimits.UNREADABLE, IncomingShares.TOO_MANY)) {
            assertContains(shared.problem.orEmpty(), problem)
        }
    }

    @Test
    fun cancellingDropsTheContentEvenWhileItIsRead() = test { phone, _ ->
        val slow = CompletableDeferred<AttachedImage?>()
        var read = 0
        phone.incoming.receive("Old", listOf(suspend { slow.await() })) { read += 1 }
        runCurrent()
        assertEquals(true to 0, phone.incoming.current?.isReading to read)
        phone.incoming.cancel()
        phone.incoming.receive("New")
        slow.complete(photo)
        runCurrent()
        assertEquals(1, read, "the source is told that it may delete the images")
        val shared = assertNotNull(phone.incoming.current)
        assertEquals(Triple("New", 0, false), Triple(shared.text, shared.images.size, shared.isReading))
        phone.incoming.cancel()
        assertEquals(emptyList(), phone.toasts())
        assertFalse(phone.pick())
    }

    @Test
    fun aSecondShareJoinsTheFirst() = test { phone, _ ->
        phone.incoming.receive("One", pictures(4))
        phone.incoming.receive("Two", pictures(4))
        runCurrent()
        val shared = assertNotNull(phone.incoming.current)
        assertEquals("One\n\nTwo" to ImageLimits.MAX_IMAGES, shared.text to shared.images.size)
        assertEquals(IncomingShares.TOO_MANY, shared.problem)
    }

    @Test
    fun itWaitsForAComputer() = runTest {
        val phone = TestApp(this)
        phone.show()
        phone.incoming.receive("Look")
        runCurrent()
        val desk = phone.paired("desk")
        phone.app.visibilityChanged(false)
        desk.reachable = false
        phone.show()
        desk.reachable = true
        phone.app.retry()
        runCurrent()
        assertTrue(phone.pick())
        assertEquals("Look", phone.composer.text)
    }

    @Test
    fun theMostRecentChatComesFirst() {
        val chats = listOf("old" to 1L, "new" to 3L, "middle" to 2L).map { (id, at) -> ChatSummary(id, "w1", updatedAtSecs = at) }
        assertEquals(listOf("new", "middle", "old"), IncomingShares.targets(chats).map { it.chatId })
    }

    private companion object {
        const val NEW_CHAT = """{"chat_id":"c2","workspace_id":"w1","provider":"claude"}"""
    }
}
