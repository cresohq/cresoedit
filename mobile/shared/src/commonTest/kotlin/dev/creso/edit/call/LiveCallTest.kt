package dev.creso.edit.call

import dev.creso.edit.api.CallCommand
import dev.creso.edit.api.CallEvent
import dev.creso.edit.api.CallRequest
import dev.creso.edit.api.CallSpeaker
import dev.creso.edit.api.CallState
import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.platform.CallAudioEvent
import dev.creso.edit.platform.Heard
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

@OptIn(ExperimentalCoroutinesApi::class)
class LiveCallTest {
    private val audio = FakeCallAudio()
    private val connections = mutableListOf<FakeCallConnection>()
    private val networkChanges = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
    private var reachable = true
    private val computer get() = connections.last()
    private val ears get() = audio.sound

    private fun TestScope.call(choice: CallChoice = CallChoice()): LiveCall {
        val open = suspend {
            if (!reachable) throw NoAnswerException()
            FakeCallConnection().also(connections::add)
        }
        return LiveCall(backgroundScope, audio, open, networkChanges, choice).also {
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
        val call = call(CallChoice(provider = "codex", language = "en-US"))
        assertEquals(CallStatus.Connecting, call.status)
        assertEquals(listOf<CallCommand>(CallCommand.Start(provider = "codex", language = "en-US")), computer.said)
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
        assertEquals(CallCommand.Start("call-1", language = "de-DE"), computer.said.single())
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
        assertEquals(CallCommand.Interrupt, computer.said.last())
        assertFalse(ears.isListening)
        ears.emit(CallAudioEvent.Resumed)
        runCurrent()
        assertTrue(ears.isListening)
        ears.emit(CallAudioEvent.HangUp)
        runCurrent()
        assertEquals(CallStatus.Ended, call.status)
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
}
