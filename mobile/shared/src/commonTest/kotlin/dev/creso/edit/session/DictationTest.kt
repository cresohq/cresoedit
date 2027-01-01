package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.api.CompanionApi
import dev.creso.edit.live.ChatRef
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

private const val DICTATION = "/api/v1/dictation"
private const val PREPARE = "/api/v1/dictation/prepare"
private const val PROMPT = "/api/v1/workspaces/w1/chats/c1/prompt"

@OptIn(ExperimentalCoroutinesApi::class)
class DictationTest {
    private val ref = ChatRef("w1", "c1")

    private class Desk(val phone: TestApp, val computer: FakeComputer, val chat: OpenChat) {
        val dictation get() = phone.app.dictation
        val composer get() = chat.composer
        val microphone get() = phone.dictationAudio.sounds.last()
        val take get() = assertNotNull(composer.speech)
        val uploads get() = computer.requestsTo(DICTATION)

        fun hears(text: String) {
            computer.answers["POST $DICTATION"] = ApiResponse(200, """{"text":"$text"}""")
        }

        fun fails(status: Int, code: String, path: String = DICTATION) {
            computer.answers["POST $path"] = ApiResponse(status, """{"error":"Problem $code.","code":"$code"}""")
        }

        fun write(send: Boolean = false) =
            dictation.write(phone.session, chat, if (send) ({ ChatActions(phone.session).send(chat) {} }) else null)
    }

    private fun test(dictationSeconds: Int? = 600, block: suspend TestScope.(Desk) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        phone.computer("desk").dictationSeconds = dictationSeconds
        val computer = phone.paired("desk")
        phone.session.openChat(ref)
        runCurrent()
        block(Desk(phone, computer, assertNotNull(phone.session.openChat)))
    }

    private fun TestScope.record(desk: Desk, tenths: Int = 20) {
        desk.dictation.start(desk.phone.session, desk.chat)
        runCurrent()
        desk.microphone.hear(tenths)
    }

    /** Lets the last word fade out, and the computer answer. */
    private fun TestScope.finish() {
        advanceTimeBy(400)
        runCurrent()
    }

    @Test
    fun whatWasSaidGoesToTheCaret() = test { desk ->
        desk.composer.type("Look at this.")
        record(desk)
        assertTrue(desk.dictation.isRecording && desk.phone.app.keepsScreenOn)
        assertEquals(2.seconds, desk.take.length)
        assertEquals(1, desk.computer.requestsTo(PREPARE).size, "the model loads while the user speaks")
        desk.hears("Fix the test")
        desk.write()
        // The end of the last word still belongs to it.
        desk.microphone.hear(1)
        finish()
        assertTrue(desk.microphone.isClosed)
        assertFalse(desk.dictation.isRecording || desk.phone.app.keepsScreenOn)
        assertEquals(21 * 3_200, desk.uploads.single().recording?.bytes?.size)
        assertEquals("Look at this. Fix the test", desk.composer.text)
        assertNull(desk.composer.speech)
        assertTrue(desk.computer.requestsTo(PROMPT).isEmpty())
    }

    @Test
    fun stopAndSendSendsItOnce() = test { desk ->
        desk.composer.type("Please")
        record(desk)
        desk.hears("fix the test")
        desk.write(send = true)
        desk.write(send = true)
        finish()
        assertEquals(1, desk.uploads.size)
        assertTrue("\"Please fix the test\"" in desk.computer.requestsTo(PROMPT).single().body.toString())
        assertEquals("", desk.composer.text)
    }

    @Test
    fun aFailedRecordingIsKeptUntilItWorks() = test { desk ->
        record(desk)
        desk.computer.reachable = false
        desk.write(send = true)
        finish()
        assertEquals(Take.Stage.Kept, desk.take.stage)
        assertEquals(CompanionApi.NO_ANSWER, desk.take.problem)
        desk.computer.reachable = true
        desk.fails(503, "failed")
        desk.write()
        finish()
        assertEquals("Problem failed.", desk.take.problem)
        desk.computer.lostAnswers["POST $DICTATION"] = 1
        desk.write()
        finish()
        assertEquals(CompanionApi.NO_ANSWER, desk.take.problem)
        desk.dictation.start(desk.phone.session, desk.chat)
        runCurrent()
        assertEquals(1, desk.phone.dictationAudio.sounds.size, "another recording would replace it")
        desk.hears("done")
        desk.write()
        finish()
        assertEquals("done", desk.composer.text)
        assertEquals(1, desk.uploads.map { it.recording }.distinct().size, "every try sends the same sound")
        assertTrue(desk.computer.requestsTo(PROMPT).isEmpty(), "the user decided against sending it")
    }

    @Test
    fun waitingForTheTextCanBeGivenUp() = test { desk ->
        record(desk)
        desk.hears("late")
        desk.computer.answerMillis = 60_000
        desk.write(send = true)
        finish()
        assertEquals(Take.Stage.Writing, desk.take.stage)
        desk.dictation.stopWriting(desk.composer)
        assertEquals(Take.Stage.Kept to Dictation.STOPPED, desk.take.stage to desk.take.problem)
        advanceTimeBy(120_000)
        assertEquals("", desk.composer.text)
        desk.dictation.discard(desk.composer)
        assertNull(desk.composer.speech)
    }

    @Test
    fun whateverEndsTheRecordingKeepsIt() = test { desk ->
        val app = desk.phone.app
        val ways = mapOf<String, () -> Unit>(
            Dictation.INTERRUPTED to { desk.microphone.interrupt() },
            Dictation.LEFT_APP to { app.visibilityChanged(false) },
            Dictation.LEFT_CHAT to { desk.phone.session.closeChat() },
            Dictation.CALLED to { app.calls.open(assertNotNull(app.selected), desk.phone.session, ref) },
        )
        for ((reason, end) in ways) {
            app.visibilityChanged(true)
            desk.phone.session.openChat(ref)
            runCurrent()
            val chat = assertNotNull(desk.phone.session.openChat)
            app.dictation.start(desk.phone.session, chat)
            runCurrent()
            desk.microphone.hear(5)
            end()
            runCurrent()
            assertTrue(desk.microphone.isClosed, reason)
            val take = assertNotNull(chat.composer.speech, reason)
            assertEquals(Take.Stage.Kept to reason, take.stage to take.problem)
            app.visibilityChanged(true)
            desk.phone.session.openChat(ref)
            runCurrent()
            assertEquals(take, desk.phone.session.openChat?.composer?.speech, "it is still there: $reason")
            app.dictation.discard(chat.composer)
        }
        assertEquals(listOf(Dictation.STAYS), desk.phone.toasts(), "only where the user does not see it")
        // The call goes on.
        app.dictation.start(desk.phone.session, assertNotNull(desk.phone.session.openChat))
        runCurrent()
        assertFalse(app.dictation.isRecording)
        assertEquals(Dictation.IN_CALL, desk.phone.toasts().last())
    }

    @Test
    fun theLimitIsShownAndKeepsTheRecording() = test { desk ->
        record(desk, 3_001)
        assertEquals(Take.Stage.Recording, desk.take.stage, "five minutes are not the end")
        desk.microphone.hear(2_698)
        assertNull(desk.take.timeLeft)
        desk.microphone.hear(1)
        assertEquals(30.seconds, desk.take.timeLeft)
        desk.microphone.hear(299)
        assertEquals(0.1.seconds, desk.take.timeLeft)
        assertEquals(Take.Stage.Recording, desk.take.stage)
        desk.microphone.hear(100)
        assertTrue(desk.microphone.isClosed)
        assertEquals(600.seconds, desk.take.length)
        assertEquals(Duration.ZERO, desk.take.timeLeft)
        assertEquals(Take.Stage.Kept to Dictation.FULL, desk.take.stage to desk.take.problem)
        desk.hears("all of it")
        desk.write()
        finish()
        assertEquals("all of it", desk.composer.text)
        assertEquals(600 * 32_000, desk.uploads.single().recording?.bytes?.size)
    }

    @Test
    fun aComputerWithTheOldLimitGetsALongRecordingInParts() = test(dictationSeconds = null) { desk ->
        record(desk, 6_000)
        desk.hears("half of it")
        desk.computer.lostAnswers["POST $DICTATION"] = 1
        desk.write()
        finish()
        assertEquals(CompanionApi.NO_ANSWER, desk.take.problem)
        assertEquals(600.seconds, desk.take.length, "nothing of it is lost")
        desk.computer.requests.clear()
        desk.write()
        finish()
        assertEquals("half of it half of it", desk.composer.text)
        val sizes = desk.uploads.map { assertNotNull(it.recording).bytes.size }
        assertEquals(600 * 32_000, sizes.sum())
        assertTrue(sizes.size == 2 && sizes.all { it <= 310 * 32_000 }, "$sizes")
    }

    @Test
    fun withoutAModelTheUserLearnsItAtOnce() = test { desk ->
        desk.fails(409, "no_model", PREPARE)
        record(desk, 0)
        assertTrue(desk.microphone.isClosed)
        assertNull(desk.composer.speech)
        assertEquals(listOf("Problem no_model."), desk.phone.toasts())
        // The answer took its time, and the user has said something.
        desk.computer.answerMillis = 5_000
        record(desk, 40)
        advanceTimeBy(5_001)
        assertEquals(Take.Stage.Kept to "Problem no_model.", desk.take.stage to desk.take.problem)
    }

    @Test
    fun anotherProblemWithThePreparationDoesNotStopTheUser() = test { desk ->
        desk.fails(503, "failed", PREPARE)
        record(desk)
        assertEquals(Take.Stage.Recording, desk.take.stage)
        assertTrue(desk.phone.toasts().isEmpty())
    }

    @Test
    fun aRefusedOrMissingMicrophoneIsExplained() = test { desk ->
        desk.phone.dictationAudio.problem = "Allow the microphone."
        desk.dictation.start(desk.phone.session, desk.chat)
        runCurrent()
        desk.phone.dictationAudio.problem = null
        desk.phone.dictationAudio.isAvailable = false
        desk.dictation.start(desk.phone.session, desk.chat)
        runCurrent()
        assertEquals(listOf("Allow the microphone.", Dictation.NO_MICROPHONE), desk.phone.toasts())
        assertNull(desk.composer.speech)
        assertTrue(desk.computer.requestsTo(PREPARE).isEmpty())
    }

    @Test
    fun silenceSendsNothing() = test { desk ->
        desk.composer.type("typed")
        record(desk)
        desk.hears(" ")
        desk.write(send = true)
        finish()
        assertEquals("typed", desk.composer.text)
        assertEquals(listOf(Dictation.NOTHING_SAID), desk.phone.toasts())
        assertTrue(desk.computer.requestsTo(PROMPT).isEmpty())
    }

    @Test
    fun theTextArrivesAfterTheChatWasLeft() = test { desk ->
        record(desk)
        desk.hears("Fix it")
        desk.computer.answerMillis = 2_000
        desk.write(send = true)
        finish()
        desk.phone.session.closeChat()
        advanceTimeBy(5_000)
        assertEquals(1, desk.computer.requestsTo(PROMPT).size)
    }

    @Test
    fun loudnessGoesFromSilenceToTheTop() {
        assertEquals(0f, Take.loudness(ByteArray(320)))
        assertEquals(1f, Take.loudness(ByteArray(320) { if (it % 2 == 0) 0 else -128 }))
        assertTrue(Take.loudness(FakeDictationAudio.TENTH) in 0.5f..0.8f)
        assertEquals(0f, Take.loudness(byteArrayOf(1)))
    }
}
