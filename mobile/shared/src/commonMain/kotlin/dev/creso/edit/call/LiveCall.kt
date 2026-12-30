package dev.creso.edit.call

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.CallCommand
import dev.creso.edit.api.CallConnection
import dev.creso.edit.api.CallEvent
import dev.creso.edit.api.CallRecording
import dev.creso.edit.api.CallRequest
import dev.creso.edit.api.CallSpeaker
import dev.creso.edit.api.CallState
import dev.creso.edit.live.ChatRef
import dev.creso.edit.platform.CallAudio
import dev.creso.edit.platform.CallAudioEvent
import dev.creso.edit.platform.CallSound
import dev.creso.edit.platform.Heard
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlin.time.Clock
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import kotlin.time.TimeMark
import kotlin.time.TimeSource

/** What a call shows as its state, in the app and outside of it. */
enum class CallStatus(val label: String) {
    Connecting("Connecting…"),
    Reconnecting("Connection lost. Trying again…"),
    Listening("Listening"),
    Muted("Microphone off"),
    OnHold("On hold"),
    Working("Working…"),
    Speaking("Speaking"),
    Ended("Call ended"),
}

/** One line of the transcript. */
data class CallLine(val id: Long, val who: CallSpeaker, val text: String)

/**
 * Talking to the agent of [chat] on the computer, from [start] until [status] is
 * [CallStatus.Ended]. The phone only listens when it is the user's turn and nothing is playing, so
 * it never hears itself. All of it runs on the main thread.
 */
class LiveCall(
    private val scope: CoroutineScope,
    private val audio: CallAudio,
    private val open: suspend () -> CallConnection,
    private val networkChanges: Flow<Unit>,
    private val choice: CallChoice,
    val chat: ChatRef,
    private val clock: TimeSource = TimeSource.Monotonic,
    private val now: () -> Instant = Clock.System::now,
    private val onStarted: (CallEvent.Started) -> Unit = {},
) {
    var status by mutableStateOf(CallStatus.Connecting)
        private set

    /** Whether the agent works in the chat, no matter who speaks. */
    var isWorking by mutableStateOf(false)
        private set

    /** Name of the agent, known once the computer took the call. */
    var agent by mutableStateOf("")
        private set
    val lines = mutableStateListOf<CallLine>()

    /** Agents that wait for the user. */
    val requests = mutableStateListOf<CallRequest>()

    /** The one of [requests] the voice asked about last, or else the one it asks about next. */
    val request: CallRequest? get() = requests.firstOrNull { it.id == question?.id } ?: requests.firstOrNull()

    /** What the user is saying right now. */
    var hearing by mutableStateOf("")
        private set

    /** Whether the phone already hears the user while it is [CallStatus.Listening]. */
    var isMicrophoneOpen by mutableStateOf(false)
        private set
    var isMuted by mutableStateOf(false)
        private set

    /** Why the call ended or cannot hear the user. */
    var problem by mutableStateOf<String?>(null)
        private set

    private var question by mutableStateOf<Question?>(null)
    private var running: Job? = null
    private var sound: CallSound? = null
    private val link = CallLink(open, networkChanges)
    private var callId: String? = null
    private var isConnected = false
    private var onHold = false

    /** When the computer took the call. */
    private var since: Instant? = null

    /** Whether the computer wants to hear the user itself. */
    private var takesSound = false
    private var hostState = CallState.Connecting

    /** The turn both sides are in. What belongs to an earlier one is out of date. */
    private var turn = 0L

    /** A sentence the computer has not confirmed yet, and the turn it started. */
    private var unconfirmed: CallCommand.Say? = null
    private var unconfirmedTurn = 0L

    /** When the computer last heard that the user is speaking. */
    private var toldHearing: TimeMark = clock.markNow()

    /** Whether the state of a new connection has not arrived yet. */
    private var isCatchingUp = false
    private var isPlaying = false
    private var soundsPlayed = 0
    private var waitingForSilence: Job? = null

    /** Counts the times the phone started to listen; `0` while it does not. */
    private val listening = MutableStateFlow(0)
    private var timesListened = 0

    fun start() {
        if (running != null) return
        running = scope.launch {
            audio.prepare()?.let {
                end(it)
                return@launch
            }
            val opened = audio.start(::soundChanged)
            sound = opened
            opened.show(status, since)
            val ears = launch { listening.collectLatest { if (it > 0) listen(opened) } }
            try {
                val lost = link.run(::greet, ::receive) { connected ->
                    isConnected = connected
                    update()
                }
                if (status != CallStatus.Ended) end(lost)
            } finally {
                ears.cancel()
                release()
            }
        }
    }

    /** Ends the call from here. */
    fun hangUp() {
        if (status == CallStatus.Ended) return
        end(null)
        release()
        running?.cancel()
        // The computer should not wait for this phone to come back.
        scope.launch { link.hangUp() }
    }

    fun mute(muted: Boolean) {
        isMuted = muted
        problem = null
        update()
    }

    /** The user wants to say something: silence the computer. The chat works on. */
    fun interrupt() {
        if (!isConnected || status == CallStatus.Ended) return
        takeTurn(CallState.Listening)
        link.send(CallCommand.Interrupt)
    }

    /** Stops what the agent is doing in the chat. The call goes on. */
    fun stopWork() {
        if (!isConnected || !isWorking) return
        takeTurn(CallState.Listening)
        link.send(CallCommand.StopWork)
    }

    /** Tries to go on after something else used the sound of the phone. */
    fun resume() {
        if (onHold) sound?.resume()
    }

    private fun end(reason: String?) {
        problem = reason ?: problem
        status = CallStatus.Ended
        isWorking = false
        listening.value = 0
        hearing = ""
        requests.clear()
    }

    private fun release() {
        waitingForSilence?.cancel()
        sound?.close()
        sound = null
    }

    private fun soundChanged(event: CallAudioEvent) {
        when (event) {
            CallAudioEvent.Paused -> if (!onHold) {
                onHold = true
                tellHold()
            }
            CallAudioEvent.Resumed -> if (onHold) {
                onHold = false
                link.send(CallCommand.Hold(false))
            }
            CallAudioEvent.HangUp -> hangUp()
        }
        update()
    }

    private fun tellHold() {
        if (!isConnected || isCatchingUp || status == CallStatus.Ended) return
        takeTurn(CallState.Listening)
        link.send(CallCommand.Hold(true))
    }

    private fun update() {
        if (status == CallStatus.Ended) return
        val next = when {
            !isConnected || isCatchingUp -> if (callId == null) CallStatus.Connecting else CallStatus.Reconnecting
            onHold -> CallStatus.OnHold
            hostState == CallState.Connecting -> CallStatus.Connecting
            isPlaying || hostState == CallState.Speaking -> CallStatus.Speaking
            hostState == CallState.Working -> CallStatus.Working
            isMuted -> CallStatus.Muted
            else -> CallStatus.Listening
        }
        if (next == status) return
        status = next
        if (since == null && next != CallStatus.Connecting) since = now()
        listening.value = if (next == CallStatus.Listening) ++timesListened else 0
        sound?.show(next, since)
    }

    // The computer

    private fun greet(): CallCommand {
        isCatchingUp = true
        return choice.start(callId, chat, audio.language)
    }

    private fun receive(event: CallEvent) {
        when (event) {
            is CallEvent.Started -> {
                callId = event.callId
                agent = event.agent
                takesSound = event.takesSound
                // Everything so far follows.
                lines.clear()
                requests.clear()
                question = null
                turn = 0
                onStarted(event)
            }
            is CallEvent.State -> showState(event)
            is CallEvent.Line -> showLine(CallLine(event.id, event.who, event.text))
            is CallEvent.Request -> {
                val at = requests.indexOfFirst { it.id == event.request.id }
                if (at >= 0) requests[at] = event.request else requests.add(event.request)
            }
            is CallEvent.Asking -> question = Question(event.id)
            is CallEvent.RequestDone -> requests.removeAll { it.id == event.id }
            is CallEvent.Sound -> play(event)
            is CallEvent.Failed -> endedByComputer(problemText(event))
            CallEvent.Ended -> endedByComputer(null)
            CallEvent.Pong -> Unit
        }
    }

    private fun endedByComputer(reason: String?) {
        end(reason)
        link.stop()
    }

    private fun showState(event: CallEvent.State) {
        if (event.turn < turn) return
        turn = event.turn
        hostState = event.state
        isWorking = event.working
        val wasCatchingUp = isCatchingUp
        val say = unconfirmed
        if (say != null && turn >= unconfirmedTurn) {
            unconfirmed = null
        } else if (say != null && isCatchingUp) {
            // It got lost together with the connection, and its sound with it.
            say(say.copy(recorded = false))
        }
        isCatchingUp = false
        // The computer knows nothing about it after a new connection.
        if (wasCatchingUp && onHold) tellHold()
        update()
    }

    private fun showLine(line: CallLine) {
        val at = lines.indexOfLast { it.id == line.id }
        if (at >= 0) lines[at] = line else lines.add(line)
    }

    // The voice

    private fun play(event: CallEvent.Sound) {
        val output = sound
        if (event.turn < turn || onHold || output == null) {
            question?.isCut = true
            return
        }
        output.play(event.pcm)
        question?.hasSound = true
        soundsPlayed += 1
        isPlaying = true
        update()
        if (waitingForSilence?.isActive != true) waitingForSilence = scope.launch { awaitSilence(output) }
    }

    private suspend fun awaitSilence(output: CallSound) {
        do {
            val played = soundsPlayed
            output.awaitSilence()
            delay(ECHO)
        } while (played != soundsPlayed)
        isPlaying = false
        update()
    }

    // The user

    private suspend fun listen(input: CallSound) {
        var failures = 0
        while (true) {
            var heard: Heard? = null
            val recording = Recording { link.send(CallRecording(it)) }
            try {
                val onText = { text: String ->
                    showHearing(text)
                    if (takesSound && hearing.isNotEmpty()) recording.begin()
                }
                val language = choice.language ?: audio.language
                heard = input.listen(language, { isMicrophoneOpen = it }, onText, recording::add)
            } finally {
                isMicrophoneOpen = false
                val wasHearing = hearing.isNotEmpty()
                hearing = ""
                if (wasHearing && heard !is Heard.Words) link.send(CallCommand.Hearing(false))
            }
            when (heard) {
                is Heard.Words -> {
                    problem = null
                    // The phone only listens when everything was played.
                    val answers = question?.takeIf { it.hasSound && !it.isCut }?.id
                    say(CallCommand.Say(heard.text, answers, heard.isRecorded && recording.isSending))
                    return
                }
                Heard.Nothing -> {
                    failures = 0
                    delay(LISTEN_AGAIN)
                }
                is Heard.Failed -> {
                    failures += 1
                    if (failures == MAX_FAILURES) {
                        mute(true)
                        problem = heard.reason
                        return
                    }
                    delay(AFTER_FAILURE)
                }
            }
        }
    }

    private fun showHearing(text: String) {
        if (text.isBlank()) return
        if (hearing.isEmpty() || toldHearing.elapsedNow() >= TELL_HEARING) {
            toldHearing = clock.markNow()
            link.send(CallCommand.Hearing(true))
        }
        hearing = text
    }

    private fun say(what: CallCommand.Say) {
        takeTurn(CallState.Working)
        unconfirmed = what
        unconfirmedTurn = turn
        link.send(what)
    }

    /** The computer does the same as soon as it hears about it. */
    private fun takeTurn(next: CallState) {
        turn += 1
        question?.isCut = true
        hostState = next
        waitingForSilence?.cancel()
        isPlaying = false
        sound?.stopPlaying()
        update()
    }

    /** A question of the voice. An answer to it only counts when all of it was played. */
    private class Question(val id: String) {
        var hasSound = false
        var isCut = false
    }

    internal companion object {
        /** What the room and a Bluetooth speaker still play after the last sample. */
        val ECHO = 250.milliseconds
        val LISTEN_AGAIN = 300.milliseconds
        val AFTER_FAILURE = 1.seconds

        /** How often the computer hears that the user is still speaking. */
        val TELL_HEARING = 5.seconds
        const val MAX_FAILURES = 3

        fun problemText(failed: CallEvent.Failed): String = when (failed.problem) {
            "no_voice_model" -> "The computer has no voice yet. Download it in CresoEdit under Settings → Speech."
            "no_voice" -> "CresoEdit cannot speak on this computer yet."
            "too_slow" -> "This computer is too slow to speak without gaps."
            "busy" -> "Another device is in a call with this computer."
            "voice" -> "The voice on the computer stopped working."
            else -> failed.message.ifEmpty { "The call failed." }
        }
    }
}
