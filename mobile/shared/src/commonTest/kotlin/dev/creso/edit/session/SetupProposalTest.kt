package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.live.ChatRef
import dev.creso.edit.live.json
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertSame
import kotlin.test.assertTrue

/** Setup changes an agent proposes: the user chooses, and the first answer counts. */
@OptIn(ExperimentalCoroutinesApi::class)
class SetupProposalTest {
    private val setupPath = "/api/v1/workspaces/w1/chats/c1/setup"
    private val answered = "The proposed changes were already answered."

    private fun open(id: String) = """,
        "pending_setup":{"request_id":"$id","changes":[
            {"area":"Setting","title":"font_size","old":"14","new":"16","checked":true},
            {"area":"Setting","title":"soft_wrap","old":"false","new":"true","checked":false},
            {"area":"MCP server","title":"docs","new":"npx docs","checked":true,"on_computer":true}]}"""

    private class Desk(val phone: TestApp, val computer: FakeComputer) {
        val actions = ChatActions(phone.session)
        val chat get() = assertNotNull(phone.session.openChat)
        val choice get() = assertNotNull(chat.setup)
    }

    private fun test(block: suspend TestScope.(Desk) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        val desk = Desk(phone, phone.paired("desk"))
        desk.computer.chatDetails = open("s1")
        phone.session.openChat(ChatRef("w1", "c1"))
        runCurrent()
        block(desk)
    }

    /** The computer shows the chat with other [details]. */
    private fun TestScope.update(desk: Desk, details: String) {
        desk.computer.emit("""{"type":"chat_updated","workspace_id":"w1","chat":${desk.computer.chat(more = details)}}""")
        runCurrent()
    }

    @Test
    fun onlyTheCheckedChangesAreNamed() = test { desk ->
        assertEquals(setOf(0), desk.choice.checked, "a new MCP server is confirmed on the computer")
        desk.choice.toggle(2)
        desk.choice.toggle(1)
        assertEquals(setOf(0, 1), desk.choice.checked)
        desk.choice.toggle(0)
        desk.actions.answerSetup(desk.chat, accepted = true)
        runCurrent()
        assertEquals(
            json("""{"request_id":"s1","accepted":true,"checked":[1]}"""),
            desk.computer.requestsTo(setupPath).single().body,
        )
        assertEquals(listOf("Changes confirmed"), desk.phone.toasts())
    }

    @Test
    fun aRejectionNamesNoChange() = test { desk ->
        desk.choice.toggle(0)
        desk.actions.answerSetup(desk.chat, accepted = true)
        runCurrent()
        assertEquals(emptyList(), desk.computer.requestsTo(setupPath), "there is nothing to apply")
        desk.choice.toggle(0)
        desk.actions.answerSetup(desk.chat, accepted = false)
        runCurrent()
        assertEquals(
            json("""{"request_id":"s1","accepted":false,"checked":[]}"""),
            desk.computer.requestsTo(setupPath).single().body,
        )
    }

    @Test
    fun anUpdateKeepsWhatIsChecked() = test { desk ->
        desk.choice.toggle(1)
        val before = desk.choice
        update(desk, open("s1") + ""","supports_images":true""")
        assertSame(before, desk.choice)
        update(desk, open("s2"))
        assertEquals(setOf(0), desk.choice.checked, "another proposal")
        assertEquals(emptyList(), desk.phone.toasts())
    }

    @Test
    fun anAnswerOnTheComputerClosesIt() = test { desk ->
        update(desk, ""","setup_answered":"s1"""")
        assertNull(desk.chat.setup)
        assertEquals(listOf(answered), desk.phone.toasts())
    }

    @Test
    fun aStoppedChatClosesItWithoutAWord() = test { desk ->
        update(desk, "")
        assertNull(desk.chat.setup)
        assertEquals(emptyList(), desk.phone.toasts())
    }

    @Test
    fun theOwnAnswerIsNotAnsweredElsewhere() = test { desk ->
        desk.computer.answerMillis = 1_000
        desk.actions.answerSetup(desk.chat, accepted = true)
        desk.actions.answerSetup(desk.chat, accepted = false)
        runCurrent()
        update(desk, ""","setup_answered":"s1"""")
        advanceTimeBy(2_000)
        assertEquals(1, desk.computer.requestsTo(setupPath).size)
        assertEquals(listOf("Changes confirmed"), desk.phone.toasts())
    }

    @Test
    fun aRefusedAnswerCanBeGivenAgain() = test { desk ->
        desk.computer.answers["POST $setupPath"] = ApiResponse(409, """{"error":"No window is open"}""")
        desk.actions.answerSetup(desk.chat, accepted = true)
        assertTrue(desk.choice.sending)
        runCurrent()
        assertFalse(desk.choice.sending)
        assertEquals(listOf("No window is open"), desk.phone.toasts())
    }
}
