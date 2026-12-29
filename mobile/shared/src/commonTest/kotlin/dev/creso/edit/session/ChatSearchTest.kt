package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.live.ChatRef
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertSame

/** The search above the chats, which runs on the computer. */
@OptIn(ExperimentalCoroutinesApi::class)
class ChatSearchTest {
    private val path = "/api/v1/workspaces/w1/search"

    private class Desk(val phone: TestApp, val computer: FakeComputer) {
        val session get() = phone.session
        val search get() = phone.session.search
        val hits get() = assertIs<SearchState.Found>(search.state).results.hits.map { it.chatId }
    }

    private fun test(block: suspend TestScope.(Desk) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        block(Desk(phone, phone.paired("desk")))
    }

    private fun Desk.finds(chat: String, on: String = path, more: String = "") {
        computer.answers["POST $on"] = ApiResponse(200, """{"hits":[{"chat_id":"$chat"$more}],"more":false}""")
    }

    private fun Desk.queries(on: String = path) = computer.requestsTo(on).map { it.body.toString() }

    @Test
    fun fastTypingSearchesOnce() = test { desk ->
        desk.finds("c1")
        assertNull(desk.search.state)
        for (text in listOf("n", "ne", "need")) {
            desk.search.type(text)
            advanceTimeBy(100)
        }
        assertEquals(emptyList(), desk.queries())
        desk.search.type("need ")
        assertEquals(SearchState.Running, desk.search.state)
        advanceTimeBy(300)
        assertEquals(listOf("""{"query":"need"}"""), desk.queries(), "a space at the end is not another search")
        assertEquals(listOf("c1"), desk.hits)
    }

    @Test
    fun resultsOfAnOlderQueryNeverShow() = test { desk ->
        desk.finds("old")
        desk.computer.answerMillis = 1_000
        desk.search.type("old")
        advanceTimeBy(500)
        assertEquals(1, desk.queries().size)
        desk.finds("new")
        desk.search.type("new")
        advanceTimeBy(1_200)
        assertEquals(SearchState.Running, desk.search.state)
        advanceTimeBy(200)
        assertEquals(listOf("new"), desk.hits)
        desk.search.type("newer")
        assertEquals(SearchState.Running, desk.search.state, "hits of the text before are gone at once")
    }

    @Test
    fun anEmptyFieldBringsTheListBack() = test { desk ->
        desk.finds("c1")
        desk.search.type("need")
        advanceTimeBy(400)
        assertEquals(listOf("c1"), desk.hits)
        desk.search.clear()
        assertNull(desk.search.state)
        desk.search.type("  ")
        desk.search.type("need")
        desk.search.clear()
        advanceTimeBy(1_000)
        assertNull(desk.search.state)
        assertEquals(1, desk.queries().size, "nothing runs without a query")
    }

    @Test
    fun withoutAConnectionItSaysSoAndGoesOnLater() = test { desk ->
        desk.finds("c1")
        desk.computer.reachable = false
        desk.computer.live.drop()
        desk.search.type("need")
        advanceTimeBy(400)
        assertEquals(SearchState.NoConnection, desk.search.state)
        desk.computer.reachable = true
        advanceTimeBy(60_000)
        assertEquals(listOf("c1"), desk.hits)
    }

    @Test
    fun aDeadConnectionDoesNotKeepItWaiting() = test { desk ->
        desk.finds("c1")
        desk.computer.silent = true
        desk.search.type("need")
        advanceTimeBy(400)
        assertEquals(SearchState.Running, desk.search.state)
        desk.computer.live.drop()
        advanceTimeBy(20_000)
        assertEquals(SearchState.NoConnection, desk.search.state)
        desk.search.type("needle")
        assertEquals(SearchState.NoConnection, desk.search.state)
        desk.computer.silent = false
        desk.search.retry()
        advanceTimeBy(1_000)
        assertEquals(listOf("c1"), desk.hits)
        assertEquals(listOf("""{"query":"needle"}"""), desk.queries())
    }

    @Test
    fun aSearchLostWithItsConnectionStartsAgain() = test { desk ->
        desk.finds("c1")
        desk.computer.silent = true
        desk.search.type("need")
        advanceTimeBy(400)
        desk.computer.silent = false
        desk.computer.live.drop()
        advanceTimeBy(2_000)
        assertEquals(listOf("c1"), desk.hits)
    }

    @Test
    fun aComputerThatIsJustEndingCountsAsNoConnection() = test { desk ->
        desk.computer.answers["POST $path"] = ApiResponse(503, """{"error":"CresoEdit remote server is shutting down."}""")
        desk.search.type("need")
        advanceTimeBy(400)
        assertEquals(SearchState.NoConnection, desk.search.state)
    }

    @Test
    fun anErrorOfTheComputerCanBeRetried() = test { desk ->
        desk.computer.answers["POST $path"] = ApiResponse(500, """{"error":"The search failed on the computer."}""")
        desk.search.type("need")
        advanceTimeBy(400)
        assertEquals(SearchState.Failed("The search failed on the computer."), desk.search.state)
        desk.finds("c1")
        desk.search.retry()
        runCurrent()
        assertEquals(listOf("c1"), desk.hits)
    }

    @Test
    fun anotherProjectIsSearchedForTheSameWords() = test { desk ->
        val other = "/api/v1/workspaces/w2/search"
        desk.finds("c1")
        desk.finds("b1", on = other)
        desk.search.type("need")
        advanceTimeBy(400)
        desk.session.selectWorkspace("w2")
        runCurrent()
        assertEquals("w2" to listOf("b1"), assertIs<SearchState.Found>(desk.search.state).workspace to desk.hits)
    }

    @Test
    fun aHitOpensItsChatAtTheMessage() = test { desk ->
        desk.finds("c1", more = ""","message_index":1,"archived":true""")
        desk.search.type("need")
        advanceTimeBy(400)
        val hit = assertIs<SearchState.Found>(desk.search.state).results.hits.single()
        val listed = assertNotNull(desk.session.listed(ChatRef("w1", "c1")))
        assertEquals(hit.copy(title = listed.title, archived = false), desk.search.current("w1", hit), "it was restored and renamed since")
        assertNotEquals(hit.title, listed.title)
        val ref = ChatRef("w1", hit.chatId)
        desk.session.openChat(ref, hit.messageIndex)
        runCurrent()
        val chat = assertNotNull(desk.session.openChat)
        assertEquals(1, chat.jumpTo)
        chat.jumpTo = null
        desk.session.openChat(ref, 0)
        assertSame(chat, desk.session.openChat)
        assertEquals(0, chat.jumpTo, "next to the list, an open chat jumps as well")
        desk.session.closeChat()
        assertEquals(listOf("c1"), desk.hits, "going back leads to the results")
    }

    @Test
    fun aComputerThatStopsOfferingItShowsTheList() = test { desk ->
        desk.finds("c1")
        desk.search.type("need")
        advanceTimeBy(400)
        assertEquals(true, desk.session.me?.chatSearch)
        desk.computer.searches = false
        desk.computer.live.drop()
        advanceTimeBy(5_000)
        assertEquals(false, desk.session.me?.chatSearch)
        assertNull(desk.search.state)
    }
}
