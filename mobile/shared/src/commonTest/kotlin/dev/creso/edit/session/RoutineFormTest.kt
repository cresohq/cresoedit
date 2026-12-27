package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.logic.RoutineAction
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

@OptIn(ExperimentalCoroutinesApi::class)
class RoutineFormTest {
    private val routines = "/api/v1/workspaces/w1/routines"

    private fun details(id: String? = null, version: String? = null, name: String = "", confirmed: Boolean = false): String {
        val known = if (id == null) "" else """"id":"$id","version":"$version","""
        return """{$known"name":"$name","prompt":"$name","schedule":{"repeat":"daily","every":1,"unit":"days",""" +
            """"time":"09:00","start":"2026-12-20","ends":"never"},"provider":"claude","folder":"project",""" +
            """"catch_up":true,"today":"2026-12-20","time_zone":"Europe/Berlin","utc_offset_secs":3600,"full_auto_confirmed":$confirmed}"""
    }

    private fun test(block: suspend TestScope.(TestApp, FakeComputer) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        val computer = phone.paired("mac")
        computer.answers["GET $routines/new"] = ApiResponse(200, details())
        computer.answers["GET $routines/r1"] = ApiResponse(200, details("r1", "v1", "Triage"))
        block(phone, computer)
    }

    private fun refusal(status: Int, code: String, message: String) = ApiResponse(status, """{"error":"$message","code":"$code"}""")

    private fun TestScope.open(phone: TestApp, routine: String?): RoutineForm {
        RoutineActions(phone.session).open("w1", routine)
        advanceTimeBy(100)
        return assertNotNull(phone.session.routineForm)
    }

    private fun FakeComputer.sent(method: String, path: String) = requests.filter { it.method == method && it.path == path }
        .map { assertNotNull(it.body).jsonObject }

    @Test
    fun aNewRoutineIsConfirmedOnceAndCreatedOnce() = test { phone, computer ->
        val form = open(phone, null)
        form.edit { copy(name = " Triage ", prompt = "Look") }
        var agree: (() -> Unit)? = null
        form.save { agree = it }
        advanceTimeBy(100)
        assertTrue(computer.sent("POST", routines).isEmpty(), "nothing is sent before the user agreed")

        computer.lostAnswers["POST $routines"] = 1
        assertNotNull(agree).invoke()
        advanceTimeBy(5_000)
        val sent = computer.sent("POST", routines)
        assertEquals(2, sent.size)
        assertEquals(1, sent.map { it["request_id"] }.toSet().size, "a repeat carries the same ID")
        assertEquals("Triage" to "true", sent[0].getValue("name").jsonPrimitive.content to sent[0].getValue("confirm_full_auto").jsonPrimitive.content)
        assertNull(phone.session.routineForm)
        assertEquals(listOf("Routine saved"), phone.toasts())
    }

    @Test
    fun aConfirmedProjectIsNotAskedAgain() = test { phone, computer ->
        computer.answers["GET $routines/new"] = ApiResponse(200, details(confirmed = true))
        val form = open(phone, null)
        form.edit { copy(name = "Triage", prompt = "Look") }
        form.save { error("asked again") }
        advanceTimeBy(100)
        val sent = computer.sent("POST", routines).single()
        assertEquals("false", sent.getValue("confirm_full_auto").jsonPrimitive.content, "the user did not agree here")
    }

    @Test
    fun aRevokedConfirmationIsAskedForAgain() = test { phone, computer ->
        computer.answers["GET $routines/new"] = ApiResponse(200, details(confirmed = true))
        computer.answers["POST $routines"] = refusal(409, "confirm_full_auto", "Confirm first.")
        val form = open(phone, null)
        form.edit { copy(name = "Triage", prompt = "Look") }
        var agree: (() -> Unit)? = null
        form.save { agree = it }
        advanceTimeBy(100)
        assertFalse(form.busy)
        computer.answers.remove("POST $routines")
        assertNotNull(agree).invoke()
        advanceTimeBy(100)
        val sent = computer.sent("POST", routines).map { it.getValue("confirm_full_auto").jsonPrimitive.content }
        assertEquals(listOf("false", "true"), sent)
    }

    @Test
    fun invalidInputAndNoAnswerKeepWhatWasTyped() = test { phone, computer ->
        val form = open(phone, "r1")
        assertFalse(form.isChanged)
        form.edit { copy(name = "") }
        assertTrue(form.isChanged)
        form.save { error("asked") }
        assertEquals("Give the routine a name.", form.problem)

        form.edit { copy(name = "Bugs") }
        assertNull(form.problem)
        computer.reachable = false
        form.save { error("asked") }
        advanceTimeBy(5_000)
        assertEquals("No answer from CresoEdit. Check the connection and try again.", form.problem)
        assertEquals("Bugs", form.draft?.name)
        assertFalse(form.busy)

        computer.reachable = true
        form.save { error("asked") }
        advanceTimeBy(100)
        assertEquals("v1", computer.sent("PUT", "$routines/r1").single().getValue("version").jsonPrimitive.content)
        assertNull(phone.session.routineForm)
    }

    @Test
    fun aRoutineChangedElsewhereIsOnlyReplacedOnRequest() = test { phone, computer ->
        val form = open(phone, "r1")
        form.edit { copy(name = "Mine") }
        computer.answers["PUT $routines/r1"] = refusal(409, "changed", "This routine was changed.")
        form.save { error("asked") }
        advanceTimeBy(100)
        assertEquals("This routine was changed. What you typed is still here.", form.problem)
        assertEquals(RoutineFix.Replace, form.fix)

        computer.answers.remove("PUT $routines/r1")
        computer.answers["GET $routines/r1"] = ApiResponse(200, details("r1", "v2", "Theirs"))
        form.apply(RoutineFix.Replace) { error("asked") }
        advanceTimeBy(100)
        val last = computer.sent("PUT", "$routines/r1").last()
        assertEquals("v2" to "Mine", last.getValue("version").jsonPrimitive.content to last.getValue("name").jsonPrimitive.content)
        assertNull(phone.session.routineForm)
    }

    @Test
    fun aRoutineDeletedElsewhereCanBecomeANewOne() = test { phone, computer ->
        computer.answers["GET $routines/r1"] = ApiResponse(200, details("r1", "v1", "Triage", confirmed = true))
        val form = open(phone, "r1")
        form.edit { copy(name = "Mine") }
        computer.answers["PUT $routines/r1"] = refusal(404, "gone", "This routine was deleted.")
        form.save { error("asked") }
        advanceTimeBy(100)
        assertEquals(RoutineFix.SaveAsNew, form.fix)
        assertTrue(computer.sent("POST", routines).isEmpty(), "it does not come back on its own")
        form.apply(RoutineFix.SaveAsNew) { error("asked") }
        advanceTimeBy(100)
        assertEquals("Mine", computer.sent("POST", routines).single().getValue("name").jsonPrimitive.content)
    }

    @Test
    fun nothingChangesWhileItIsSaved() = test { phone, computer ->
        val form = open(phone, "r1")
        form.edit { copy(name = "Sent") }
        computer.lostAnswers["PUT $routines/r1"] = 1
        form.save { error("asked") }
        advanceTimeBy(100)
        assertTrue(form.busy)
        form.edit { copy(name = "Typed too late") }
        assertEquals("Sent", form.draft?.name)
        advanceTimeBy(5_000)
        assertNull(phone.session.routineForm)
    }

    @Test
    fun aFormThatDidNotLoadCanBeTriedAgain() = test { phone, computer ->
        computer.answers["GET $routines/new"] = refusal(409, "off", "Routines are turned off.")
        val form = open(phone, null)
        assertEquals("Routines are turned off." to null, form.problem to form.draft)
        computer.answers["GET $routines/new"] = ApiResponse(200, details())
        val before = computer.requests.count { it.path == "$routines/new" }
        computer.answerMillis = 10
        form.load()
        form.load()
        advanceTimeBy(100)
        assertEquals(before + 1, computer.requests.count { it.path == "$routines/new" }, "a double tap loads once")
        assertNull(form.problem)
        assertNotNull(form.draft)
    }

    @Test
    fun aSavedModelStaysSelectable() = test { phone, computer ->
        computer.answers["GET /api/v1/workspaces/w1/providers/claude/models"] = ApiResponse(
            200, """{"models":[{"id":"opus","label":"Opus","thinking":[{"option":"effort","value":"high","label":"High"}]}]}""",
        )
        val form = open(phone, "r1")
        form.edit { copy(model = "old-model", profileId = "gone") }
        assertEquals(listOf("opus", "old-model"), form.models.map { it.id })
        assertEquals(listOf("Removed account"), form.accounts.map { it.label })
        assertEquals("claude (not available)", form.providers.single().displayName)
        form.pickModel("opus")
        assertEquals(listOf("High"), form.levels.map { it.label })
    }

    @Test
    fun oneRunPerPress() = test { phone, computer ->
        val actions = RoutineActions(phone.session)
        computer.lostAnswers["POST $routines/r1/run"] = 1
        actions.act("w1", "r1", RoutineAction.Run)
        actions.act("w1", "r1", RoutineAction.Run)
        advanceTimeBy(5_000)
        val runs = computer.sent("POST", "$routines/r1/run").map { it["request_id"] }
        assertEquals(2 to 1, runs.size to runs.toSet().size)
        actions.act("w1", "r1", RoutineAction.Run)
        advanceTimeBy(100)
        assertNotEquals(runs.first(), computer.sent("POST", "$routines/r1/run").last()["request_id"])
    }

    @Test
    fun stopGoesOutWhileAnotherActionWaits() = test { phone, computer ->
        val actions = RoutineActions(phone.session)
        computer.lostAnswers["POST $routines/r1/pause"] = 1
        actions.act("w1", "r1", RoutineAction.Pause)
        actions.act("w1", "r1", RoutineAction.Stop)
        advanceTimeBy(500)
        assertEquals(1, computer.requests.count { it.path == "$routines/r1/stop" })
    }

    @Test
    fun deletingWhatIsGoneIsNoProblem() = test { phone, computer ->
        val actions = RoutineActions(phone.session)
        computer.answers["DELETE $routines/r1"] = refusal(404, "gone", "This routine was deleted.")
        computer.answers["POST $routines/r1/resume"] = ApiResponse(403, """{"error":"Remote approvals are off"}""")
        actions.act("w1", "r1", RoutineAction.Delete)
        advanceTimeBy(100)
        assertEquals(emptyList(), phone.toasts())
        actions.act("w1", "r1", RoutineAction.Resume)
        advanceTimeBy(100)
        assertEquals(listOf(ROUTINES_NEED_APPROVALS), phone.toasts())
    }
}
