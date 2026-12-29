package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.api.FileMention
import dev.creso.edit.live.ChatRef
import dev.creso.edit.live.json
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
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
import kotlin.test.assertSame
import kotlin.test.assertTrue

/** Rejecting a plan with a reason: the reason arrives once, or the user still has it. */
@OptIn(ExperimentalCoroutinesApi::class)
class PlanRejectionTest {
    private val ref = ChatRef("w1", "c1")
    private val planPath = "/api/v1/workspaces/w1/chats/c1/plan"
    private val reason = "One coupon per order"
    private val open = """,
        "pending_plan":{"request_id":"p1","name":"Coupons","decision":"Pending"},"rejection_reason_for":"p1""""

    private class Desk(val phone: TestApp, val computer: FakeComputer) {
        val session get() = phone.session
        val actions = ChatActions(phone.session)
        val chat get() = assertNotNull(session.openChat)
        val composer get() = chat.composer
        val draft get() = assertNotNull(composer.rejection)
    }

    /** A chat whose plan the user is about to reject with [reason]. */
    private fun test(block: suspend TestScope.(Desk) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        val desk = Desk(phone, phone.paired("desk"))
        desk.computer.chatDetails = open
        desk.session.openChat(ref)
        runCurrent()
        desk.composer.startRejection("p1")
        desk.draft.text = " $reason\n"
        block(desk)
    }

    /** The computer shows the chat with other [details]. */
    private fun TestScope.update(desk: Desk, details: String) {
        desk.computer.chatDetails = details
        desk.computer.emit("""{"type":"chat_updated","workspace_id":"w1","chat":${desk.computer.chat(more = details)}}""")
        runCurrent()
    }

    @Test
    fun theReasonGoesWithTheRejection() = test { desk ->
        assertTrue(desk.actions.rejectPlan(desk.chat, desk.draft))
        assertEquals(
            json("""{"request_id":"p1","accepted":false,"reason":"$reason"}"""),
            desk.computer.requestsTo(planPath).single().body,
        )
        assertNull(desk.composer.rejection)
        assertEquals("", desk.composer.text)
        assertEquals(listOf("Plan rejected"), desk.phone.toasts())
    }

    @Test
    fun anUpdateBeforeTheAnswerKeepsTheReasonOutOfTheMessageField() = test { desk ->
        desk.computer.answerMillis = 1_000
        val rejected = async { desk.actions.rejectPlan(desk.chat, desk.draft) }
        runCurrent()
        update(desk, "")
        assertTrue(rejected.await())
        assertEquals("", desk.composer.text)
        assertEquals(listOf("Plan rejected"), desk.phone.toasts())
    }

    @Test
    fun aLostAnswerIsAskedForAgain() = test { desk ->
        desk.computer.lostAnswers["POST $planPath"] = 2
        assertTrue(desk.actions.rejectPlan(desk.chat, desk.draft))
        assertEquals(1, desk.computer.requestsTo(planPath).map { it.body }.toSet().size)
        assertEquals(3, desk.computer.requestsTo(planPath).size)
        assertEquals(listOf("Plan rejected"), desk.phone.toasts())
    }

    @Test
    fun theRejectionGoesOnWhenTheScreenIsLeft() = test { desk ->
        desk.computer.lostAnswers["POST $planPath"] = 1
        val screen = launch { desk.actions.rejectPlan(desk.chat, desk.draft) }
        runCurrent()
        screen.cancel()
        desk.session.closeChat()
        advanceTimeBy(5_000)
        assertEquals(2, desk.computer.requestsTo(planPath).size)
        assertNull(desk.session.composer(ref).rejection)
    }

    @Test
    fun aPlanAnsweredElsewhereLeavesTheTextInTheMessageField() = test { desk ->
        desk.composer.edit("A draft", desk.phone.clock.now())
        update(desk, "")
        assertNull(desk.composer.rejection)
        assertEquals("A draft\n\n$reason", desk.composer.text)
        assertContains(desk.phone.toasts().single(), "already answered")
    }

    @Test
    fun aPlanAnsweredWhileTheChatWasClosedDoesToo() = test { desk ->
        desk.session.closeChat()
        desk.computer.chatDetails = ""
        desk.session.openChat(ref)
        runCurrent()
        assertEquals(reason, desk.composer.text)
        assertContains(desk.phone.toasts().single(), "already answered")
    }

    @Test
    fun aReasonThatWasNotTypedLeavesNothingBehind() = test { desk ->
        desk.draft.text = " "
        update(desk, "")
        assertNull(desk.composer.rejection)
        assertEquals("", desk.composer.text)
        assertEquals(emptyList(), desk.phone.toasts())
    }

    @Test
    fun theReasonIsPartOfTheSavedDraft() = test { desk ->
        assertEquals(mapOf(ref to Draft(reason)), desk.session.drafts)
        val file = FileMention("src/a.rs", "@a.rs")
        desk.composer.edit("See @a.rs", desk.phone.clock.now())
        desk.composer.files += file
        assertEquals(mapOf(ref to Draft("See @a.rs\n\n$reason", listOf(file))), desk.session.drafts)
    }

    @Test
    fun aRefusedRejectionKeepsTheText() = test { desk ->
        desk.computer.answers["POST $planPath"] = ApiResponse(409, """{"error":"This was already answered"}""")
        val draft = desk.draft
        assertFalse(desk.actions.rejectPlan(desk.chat, draft), "the chat still shows the plan")
        assertSame(draft, desk.composer.rejection)
        assertFalse(draft.sending)
        update(desk, "")
        assertEquals(reason, desk.composer.text)
        assertEquals(2, desk.phone.toasts().size)
    }

    @Test
    fun aRefusalAfterThePlanIsGoneMovesTheText() = test { desk ->
        desk.computer.answers["POST $planPath"] = ApiResponse(409, """{"error":"This was already answered"}""")
        desk.computer.answerMillis = 1_000
        val answered = async { desk.actions.rejectPlan(desk.chat, desk.draft) }
        runCurrent()
        update(desk, "")
        assertEquals("", desk.composer.text, "the answer is still open")
        assertTrue(answered.await())
        assertEquals(reason, desk.composer.text)
    }

    @Test
    fun withoutAnAnswerTheChatTellsWhetherTheReasonArrived() {
        val arrived = ""","queue_items":[{"id":7,"text":"$reason"}]"""
        for ((details, left) in listOf(arrived to "", "" to reason)) test { desk ->
            desk.computer.lostAnswers["POST $planPath"] = 3
            assertFalse(desk.actions.rejectPlan(desk.chat, desk.draft))
            assertContains(desk.phone.toasts().single(), "No answer from CresoEdit")
            update(desk, details)
            assertNull(desk.composer.rejection)
            assertEquals(left, desk.composer.text, details)
        }
    }

    /** The computer was started again meanwhile and no longer knows the rejection it carried out. */
    @Test
    fun aRefusalAfterALostAnswerDoesNotOfferAReasonThatArrived() = test { desk ->
        desk.computer.lostAnswers["POST $planPath"] = 1
        desk.computer.answers["POST $planPath"] = ApiResponse(409, """{"error":"This was already answered"}""")
        val answered = async { desk.actions.rejectPlan(desk.chat, desk.draft) }
        runCurrent()
        update(desk, ""","queue_items":[{"id":7,"text":"$reason"}]""")
        assertTrue(answered.await())
        assertEquals("", desk.composer.text)
    }

    @Test
    fun theSameReasonForAnEarlierPlanDoesNotCountAsArrived() = test { desk ->
        val earlier = ""","queue_items":[{"id":7,"text":"$reason"}]"""
        update(desk, open + earlier)
        desk.computer.lostAnswers["POST $planPath"] = 3
        assertFalse(desk.actions.rejectPlan(desk.chat, desk.draft))
        update(desk, earlier)
        assertEquals(reason, desk.composer.text)
    }

    @Test
    fun theNextPlanWaitsUntilTheRejectionIsThrough() = test { desk ->
        desk.computer.answers["POST $planPath"] = ApiResponse(409, """{"error":"This was already answered"}""")
        desk.computer.answerMillis = 1_000
        val answered = async { desk.actions.rejectPlan(desk.chat, desk.draft) }
        runCurrent()
        update(desk, open.replace("p1", "p2"))
        desk.composer.startRejection("p2")
        assertTrue(answered.await())
        assertEquals(reason, desk.composer.text)
        desk.composer.startRejection("p2")
        assertEquals("p2", desk.draft.requestId)
    }

    @Test
    fun anOlderComputerTakesNoReason() = test { desk ->
        desk.composer.cancelRejection()
        update(desk, open.substringBefore(""","rejection"""))
        assertNotNull(desk.chat.detail?.head?.pendingPlan)
        assertNull(desk.chat.detail?.head?.rejectionReasonFor)
        assertTrue(desk.actions.answerPlan(ref, "p1", false))
        assertEquals(json("""{"request_id":"p1","accepted":false}"""), desk.computer.requestsTo(planPath).single().body)
    }
}
