package dev.creso.edit.call

import dev.creso.edit.api.CallCommand
import dev.creso.edit.api.CallEvent
import dev.creso.edit.api.CallRequest
import dev.creso.edit.api.CallSpeaker
import dev.creso.edit.api.CallState
import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.live.ChatRef
import dev.creso.edit.platform.CallAudioEvent
import dev.creso.edit.platform.Heard
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class LiveCallTest {
    private val audio = FakeCallAudio()
    private val connections = mutableListOf<FakeCallConnection>()
    private val networkChanges = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
    private var reachable = true
    private val chat = ChatRef("w1", "c1")
    private val computer get() = connections.last()
    private val ears get() = audio.sound

    private fun TestScope.time() = START + currentTime.milliseconds

    private fun TestScope.call(choice: CallChoice = CallChoice()): LiveCall {
        val open = suspend {
            if (!reachable) throw NoAnswerException()
            FakeCallConnection().also(connections::add)
        }
        return LiveCall(backgroundScope, audio, open, networkChanges, choice, chat, clock = testScheduler.timeSource, now = { time() }).also {
            it.start()
            runCurrent()
        }
    }

    /** A call in which it is the user's turn. */
    private fun TestScope.listeningCall(): LiveCall = call().also {
        computer.start()
        runCurrent()
        assertEquals(CallStatus.Listening, it.status)
    }

    @Test
    fun theUserTalksAndHearsTheAnswer() = runTest {
        val call = call(CallChoice(voice = "ryan", language = "en-US"))
        assertEquals(CallStatus.Connecting, call.status)
        assertEquals(listOf<CallCommand>(CallCommand.Start(null, "w1", "c1", "ryan", "en-US")), computer.said)
        computer.start()
        runCurrent()
        assertEquals("Codex", call.agent)
        assertEquals(listOf("en-US"), ears.languages)

        ears.hears("what is")
        assertEquals("what is", call.hearing)
        ears.says("what is going on")
        runCurrent()
        assertEquals(CallStatus.Working, call.status)
        assertEquals("", call.hearing)
        assertFalse(ears.isListening)
        val expected = listOf(CallCommand.Hearing(true), CallCommand.Say("what is going on"))
        assertEquals(expected, computer.said.drop(1))

        computer.state(1, CallState.Working)
        computer.emit(CallEvent.Line(0, CallSpeaker.Agent, "The"))
        computer.emit(CallEvent.Line(0, CallSpeaker.Agent, "The tests run."))
        computer.state(1, CallState.Speaking)
        computer.emit(CallEvent.Sound(1, ByteArray(500)))
        computer.state(1, CallState.Listening)
        runCurrent()
        assertEquals(listOf(CallLine(0, CallSpeaker.Agent, "The tests run.")), call.lines.toList())
        // The phone still plays what the computer is done with.
        assertEquals(CallStatus.Speaking, call.status)
        assertFalse(ears.isListening)
        advanceTimeBy(500 + LiveCall.ECHO.inWholeMilliseconds + 2)
        assertEquals(CallStatus.Listening, call.status)
        assertTrue(ears.isListening)
    }

    @Test
    fun aChosenLanguageWinsOverTheOneOfThePhone() {
        for ((tag, _) in CallChoice.LANGUAGES) {
            assertEquals(tag, CallChoice(language = tag).start(null, chat, "de-DE").language)
            assertEquals(tag, CallChoice().start(null, chat, tag).language)
        }
        val spoken = listOf("de", "en", "fr", "es", "it", "pt", "ru", "zh", "ja", "ko")
        assertEquals(spoken, CallChoice.LANGUAGES.map { (tag, _) -> tag.substringBefore('-') })
    }

    @Test
    fun theComputerGetsTheSoundOfASentence() = runTest {
        val call = call()
        computer.start(takesSound = true)
        runCurrent()
        ears.records(1)
        runCurrent()
        assertTrue(computer.recorded.isEmpty(), "nobody spoke yet")
        ears.hears("how")
        ears.records(2, 3)
        ears.ends(Heard.Words("how are you", isRecorded = true))
        runCurrent()
        assertEquals(listOf<Byte>(1, 2, 3), computer.recorded.toList())
        val said = CallCommand.Say("how are you", recorded = true)
        assertEquals(said, computer.sent.last())

        // The computer never got it; the next connection does not have the sound.
        computer.drop()
        advanceTimeBy(10)
        computer.start(takesSound = true)
        runCurrent()
        assertEquals(said.copy(recorded = false), computer.sent.last())
        assertEquals(CallStatus.Working, call.status)
    }

    @Test
    fun soundStaysOnThePhoneUnlessItIsOfUse() = runTest {
        listeningCall()
        ears.records(1)
        ears.hears("hello")
        ears.records(2)
        ears.ends(Heard.Words("hello", isRecorded = true))
        runCurrent()
        assertEquals(CallCommand.Say("hello"), computer.sent.last())
        assertTrue(computer.recorded.isEmpty())
    }

    @Test
    fun aRecognitionWithItsOwnMicrophoneHasNoSound() = runTest {
        call()
        computer.start(takesSound = true)
        runCurrent()
        ears.records(1)
        ears.says("hello")
        runCurrent()
        assertEquals(CallCommand.Say("hello"), computer.sent.last())
    }

    @Test
    fun interruptingSilencesTheOldTurn() = runTest {
        val call = listeningCall()
        ears.says("tell me everything")
        runCurrent()
        computer.state(1, CallState.Speaking)
        computer.emit(CallEvent.Sound(1, ByteArray(5_000)))
        runCurrent()
        assertEquals(CallStatus.Speaking, call.status)

        call.interrupt()
        runCurrent()
        assertEquals(CallCommand.Interrupt, computer.said.last())
        assertTrue(ears.isListening)
        // Both were on their way already.
        computer.emit(CallEvent.Sound(1, ByteArray(5_000)))
        computer.state(1, CallState.Speaking)
        runCurrent()
        assertEquals(1, ears.played)
        assertEquals(CallStatus.Listening, call.status)
        computer.state(2, CallState.Speaking)
        computer.emit(CallEvent.Sound(2, ByteArray(10)))
        runCurrent()
        assertEquals(2, ears.played)
        assertEquals(CallStatus.Speaking, call.status)
    }

    @Test
    fun stoppingTheWorkIsNotInterrupting() = runTest {
        val call = listeningCall()
        call.stopWork()
        runCurrent()
        assertEquals(1, computer.said.size, "nothing works")
        computer.state(0, CallState.Working, working = true)
        runCurrent()
        call.interrupt()
        runCurrent()
        assertEquals(CallCommand.Interrupt, computer.said.last())
        computer.state(1, CallState.Listening, working = true)
        runCurrent()
        assertTrue(ears.isListening)
        assertTrue(call.isWorking, "the chat works on")

        call.stopWork()
        runCurrent()
        assertEquals(CallCommand.StopWork, computer.said.last())
        computer.state(2, CallState.Listening)
        runCurrent()
        assertFalse(call.isWorking)
        assertEquals(CallStatus.Listening, call.status)
    }

    @Test
    fun aMutedPhoneDoesNotListen() = runTest {
        val call = listeningCall()
        ears.hears("hm")
        call.mute(true)
        runCurrent()
        assertEquals(CallStatus.Muted, call.status)
        assertFalse(ears.isListening)
        assertEquals(CallCommand.Hearing(false), computer.sent.last())
        call.mute(false)
        runCurrent()
        assertTrue(ears.isListening)
    }

    @Test
    fun theUserSeesWhenTheMicrophoneIsOpen() = runTest {
        val call = call()
        ears.opening = 700
        computer.start()
        advanceTimeBy(600)
        assertEquals(CallStatus.Listening, call.status)
        assertFalse(call.isMicrophoneOpen)
        advanceTimeBy(200)
        assertTrue(call.isMicrophoneOpen)
        ears.says("hello")
        runCurrent()
        assertFalse(call.isMicrophoneOpen)
    }

    @Test
    fun silenceListensAgainAndBrokenRecognitionTurnsTheMicrophoneOff() = runTest {
        val call = listeningCall()
        ears.ends(Heard.Nothing)
        advanceTimeBy(LiveCall.LISTEN_AGAIN.inWholeMilliseconds + 1)
        assertTrue(ears.isListening)
        repeat(LiveCall.MAX_FAILURES) {
            ears.ends(Heard.Failed("No speech recognition."))
            advanceTimeBy(LiveCall.AFTER_FAILURE.inWholeMilliseconds + 1)
        }
        assertEquals(CallStatus.Muted, call.status)
        assertEquals("No speech recognition.", call.problem)
        call.mute(false)
        runCurrent()
        assertNull(call.problem)
        assertTrue(ears.isListening)
    }

    @Test
    fun aShortLossGoesOnWithTheCallAndLosesNoSentence() = runTest {
        val call = listeningCall()
        val first = computer
        reachable = false
        ears.says("start the tests")
        first.drop()
        runCurrent()
        assertEquals(CallStatus.Reconnecting, call.status)
        advanceTimeBy(5_000)
        reachable = true
        advanceTimeBy(1_100)
        assertEquals(2, connections.size)
        assertEquals(CallCommand.Start("call-1", "w1", "c1", language = "de-DE"), computer.said.single())
        computer.emit(CallEvent.Started("call-1", "Codex"))
        computer.emit(CallEvent.Line(0, CallSpeaker.Host, "Hello"))
        computer.state(0, CallState.Listening)
        runCurrent()
        // The computer is still in the turn before the sentence.
        assertEquals(CallCommand.Say("start the tests"), computer.said.last())
        assertEquals(CallStatus.Working, call.status)
        computer.state(1, CallState.Working)

        computer.drop()
        advanceTimeBy(1_100)
        computer.start(turn = 1)
        runCurrent()
        assertEquals(1, computer.said.size, "a confirmed sentence is not said twice")
        assertEquals(CallStatus.Listening, call.status)
    }

    @Test
    fun aLongLossEndsTheCall() = runTest {
        val call = listeningCall()
        reachable = false
        computer.drop()
        advanceTimeBy(CallLink.LOST_PATIENCE.inWholeMilliseconds + 1)
        assertEquals(CallStatus.Ended, call.status)
        assertEquals(CallLink.CONNECTION_LOST, call.problem)
        assertTrue(ears.isClosed)
    }

    @Test
    fun anUnreachableComputerIsReported() = runTest {
        reachable = false
        val call = call()
        advanceTimeBy(CallLink.FIRST_PATIENCE.inWholeMilliseconds + 1)
        assertEquals(CallStatus.Ended, call.status)
        assertEquals(CallLink.NO_ANSWER, call.problem)
        assertTrue(ears.isClosed)
    }

    @Test
    fun aDeadConnectionIsNoticed() = runTest {
        listeningCall()
        advanceTimeBy(60_000)
        assertEquals(1, connections.size, "answered pings keep the connection")
        computer.answersPings = false
        networkChanges.tryEmit(Unit)
        advanceTimeBy(2 * CallLink.PONG_TIMEOUT.inWholeMilliseconds + 2)
        assertEquals(2, connections.size)
    }

    @Test
    fun hangingUpTellsTheComputerAndFreesTheMicrophone() = runTest {
        val call = listeningCall()
        call.hangUp()
        runCurrent()
        assertEquals(CallStatus.Ended, call.status)
        assertNull(call.problem)
        assertEquals(CallCommand.HangUp, computer.said.last())
        assertTrue(computer.isClosed)
        assertTrue(ears.isClosed)
        assertFalse(ears.isListening)
        advanceTimeBy(60_000)
        assertEquals(1, connections.size)
    }

    @Test
    fun theComputerCanRefuseOrEndTheCall() = runTest {
        val call = call()
        computer.emit(CallEvent.Failed("no_voice_model", "Download the voice."))
        computer.emit(CallEvent.Ended)
        advanceTimeBy(60_000)
        assertEquals(CallStatus.Ended, call.status)
        assertTrue("Settings → Speech" in call.problem.orEmpty())
        assertEquals(1, connections.size)
        assertTrue(ears.isClosed)
    }

    @Test
    fun withoutTheMicrophoneThereIsNoCall() = runTest {
        audio.refusal = "Allow the microphone."
        val call = call()
        assertEquals(CallStatus.Ended, call.status)
        assertEquals("Allow the microphone.", call.problem)
        assertTrue(connections.isEmpty())
    }

    @Test
    fun aPhoneCallPausesTheConversation() = runTest {
        val call = listeningCall()
        ears.says("tell me everything")
        runCurrent()
        computer.state(1, CallState.Speaking)
        runCurrent()
        ears.emit(CallAudioEvent.Paused)
        runCurrent()
        assertEquals(CallStatus.OnHold, call.status)
        assertEquals(CallCommand.Hold(true), computer.said.last())
        assertFalse(ears.isListening)
        computer.state(2, CallState.Listening)
        call.resume()
        runCurrent()
        assertEquals(1, ears.resumed)

        // A new connection has to hear about it again.
        computer.drop()
        advanceTimeBy(1_100)
        computer.start(turn = 2)
        runCurrent()
        assertEquals(CallCommand.Hold(true), computer.said.last())
        assertEquals(CallStatus.OnHold, call.status)
        computer.state(3, CallState.Listening)
        ears.emit(CallAudioEvent.Resumed)
        runCurrent()
        assertEquals(CallCommand.Hold(false), computer.said.last())
        assertTrue(ears.isListening)
        ears.emit(CallAudioEvent.HangUp)
        runCurrent()
        assertEquals(CallStatus.Ended, call.status)
    }

    /** The computer asks about [id] with [sound] milliseconds of sound. */
    private fun FakeCallConnection.ask(id: String, turn: Long, sound: Int) {
        emit(CallEvent.Asking(id))
        state(turn, CallState.Speaking)
        emit(CallEvent.Sound(turn, ByteArray(sound)))
        state(turn, CallState.Listening)
    }

    @Test
    fun anAnswerNamesTheQuestionThatWasHeard() = runTest {
        val call = listeningCall()
        for (id in listOf("a", "b")) computer.emit(CallEvent.Request(CallRequest(id, "w", "c", "1")))
        runCurrent()
        assertEquals("a", call.request?.id)
        computer.ask("b", 0, 100)
        runCurrent()
        assertEquals("b", call.request?.id, "the card shows what the voice asks about")
        advanceTimeBy(100 + LiveCall.ECHO.inWholeMilliseconds + 2)
        ears.says("yes")
        runCurrent()
        assertEquals(CallCommand.Say("yes", "b"), computer.said.last())
        computer.state(1, CallState.Listening)
        runCurrent()
        ears.says("and now")
        runCurrent()
        assertEquals(CallCommand.Say("and now"), computer.said.last(), "one answer per question")
    }

    @Test
    fun aQuestionThatWasCutOffHasNoAnswer() = runTest {
        val call = listeningCall()
        computer.ask("a", 0, 5_000)
        runCurrent()
        call.interrupt()
        runCurrent()
        ears.says("yes")
        runCurrent()
        assertEquals(CallCommand.Say("yes"), computer.said.last())

        // Asked while a phone call has the sound.
        ears.emit(CallAudioEvent.Paused)
        computer.ask("a", 3, 100)
        runCurrent()
        ears.emit(CallAudioEvent.Resumed)
        runCurrent()
        ears.says("okay")
        runCurrent()
        assertEquals(CallCommand.Say("okay"), computer.said.last())
    }

    @Test
    fun theComputerKeepsHearingAboutALongSentence() = runTest {
        listeningCall()
        repeat(12) {
            ears.hears("word ".repeat(it + 1))
            advanceTimeBy(1_000)
        }
        assertEquals(List(3) { CallCommand.Hearing(true) }, computer.said.drop(1))
    }

    @Test
    fun requestsComeAndGo() = runTest {
        val call = listeningCall()
        val request = CallRequest("w/c/1", "w", "c", "1", title = "Run command")
        computer.emit(CallEvent.Request(request))
        computer.emit(CallEvent.Request(request.copy(title = "Run it")))
        runCurrent()
        assertEquals("Run it", call.requests.single().title)
        computer.emit(CallEvent.RequestDone("w/c/1"))
        runCurrent()
        assertTrue(call.requests.isEmpty())
    }

    @Test
    fun thePhoneShowsEveryChangeOfTheStateOnceOutsideOfTheApp() = runTest {
        val call = call()
        assertEquals(listOf<Pair<CallStatus, Instant?>>(CallStatus.Connecting to null), ears.shown)
        advanceTimeBy(3.seconds)
        computer.start()
        computer.state(0, CallState.Listening)
        runCurrent()
        ears.hears("what is")
        ears.says("what is going on")
        computer.state(1, CallState.Working, working = true)
        runCurrent()
        advanceTimeBy(5.seconds)
        computer.emit(CallEvent.Sound(1, ByteArray(100)))
        computer.emit(CallEvent.Sound(1, ByteArray(100)))
        computer.state(1, CallState.Listening)
        advanceTimeBy(1.seconds)
        call.mute(true)
        ears.emit(CallAudioEvent.Paused)
        ears.emit(CallAudioEvent.Paused)
        ears.emit(CallAudioEvent.Resumed)
        computer.drop()
        runCurrent()
        val expected = listOf(
            CallStatus.Listening, CallStatus.Working, CallStatus.Speaking, CallStatus.Listening,
            CallStatus.Muted, CallStatus.OnHold, CallStatus.Muted, CallStatus.Reconnecting,
        )
        assertEquals(expected, ears.shown.drop(1).map { it.first })
        // The time counts from the moment the computer took the call, also after a lost connection.
        assertEquals(setOf<Instant?>(START + 3.seconds), ears.shown.drop(1).map { it.second }.toSet())
    }

    @Test
    fun nothingShowsAnEndedCall() = runTest {
        for (end in listOf<(LiveCall) -> Unit>(
            { ears.emit(CallAudioEvent.HangUp) },
            { it.hangUp() },
            { computer.emit(CallEvent.Ended) },
            { computer.emit(CallEvent.Failed("voice", "")) },
        )) {
            val call = listeningCall()
            end(call)
            runCurrent()
            assertEquals(CallStatus.Ended, call.status)
            assertTrue(ears.isClosed)
            assertEquals(CallStatus.Listening, ears.shown.last().first)
        }
    }

    private companion object {
        val START = Instant.parse("2026-12-20T12:00:00Z")
    }
}
