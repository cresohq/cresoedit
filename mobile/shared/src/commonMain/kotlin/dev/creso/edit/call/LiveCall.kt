package dev.creso.edit.call

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.creso.edit.api.CallCommand
import dev.creso.edit.api.CallConnection
import dev.creso.edit.api.CallEvent
import dev.creso.edit.api.CallRequest
import dev.creso.edit.api.CallSpeaker
import dev.creso.edit.api.CallState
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
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

/** What a call shows as its state. */
enum class CallStatus { Connecting, Reconnecting, Listening, Muted, OnHold, Working, Speaking, Ended }

/** One line of the transcript. */
data class CallLine(val id: Long, val who: CallSpeaker, val text: String)

/**
 * A spoken conversation with an agent on the computer, from [start] until [status] is
 * [CallStatus.Ended]. The phone only listens when it is the user's turn and nothing is playing, so
 * it never hears itself. All of it runs on the main thread.
 */
class LiveCall(
    private val scope: CoroutineScope,
    private val audio: CallAudio,
    private val open: suspend () -> CallConnection,
    private val networkChanges: Flow<Unit>,
    private val choice: CallChoice,
    private val onStarted: (CallEvent.Started) -> Unit = {},
) {
    var status by mutableStateOf(CallStatus.Connecting)
        private set

    /** Name of the agent, known once the computer took the call. */
    var agent by mutableStateOf("")
        private set
    val lines = mutableStateListOf<CallLine>()

    /** Agents that wait for the user. */
    val requests = mutableStateListOf<CallRequest>()

    /** What the user is saying right now. */
    var hearing by mutableStateOf("")
        private set
    var isMuted by mutableStateOf(false)
        private set

    /** Why the call ended or cannot hear the user. */
    var problem by mutableStateOf<String?>(null)
        private set

    private var running: Job? = null
    private var sound: CallSound? = null
    private val link = CallLink(open, networkChanges)
    private var callId: String? = null
    private var isConnected = false
    private var onHold = false
    private var hostState = CallState.Connecting

    /** The turn both sides are in. What belongs to an earlier one is out of date. */
    private var turn = 0L

    /** A sentence the computer has not confirmed yet, and the turn it started. */
    private var unconfirmed: CallCommand.Say? = null
    private var unconfirmedTurn = 0L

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

    /** The user wants to say something: silence the computer. */
    fun interrupt() {
        if (!isConnected || status == CallStatus.Ended) return
        takeTurn(CallState.Listening)
        link.send(CallCommand.Interrupt)
    }

    private fun end(reason: String?) {
        problem = reason ?: problem
        status = CallStatus.Ended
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
            CallAudioEvent.Paused -> {
                interrupt()
                onHold = true
            }
            CallAudioEvent.Resumed -> onHold = false
            CallAudioEvent.HangUp -> hangUp()
        }
        update()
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
        listening.value = if (next == CallStatus.Listening) ++timesListened else 0
    }

    // The computer

    private fun greet(): CallCommand {
        isCatchingUp = true
        return choice.start(callId, audio.language)
    }

    private fun receive(event: CallEvent) {
        when (event) {
            is CallEvent.Started -> {
                callId = event.callId
                agent = event.agent
                // Everything so far follows.
                lines.clear()
                requests.clear()
                turn = 0
                onStarted(event)
            }
            is CallEvent.State -> showState(event)
            is CallEvent.Line -> showLine(CallLine(event.id, event.who, event.text))
            is CallEvent.Request -> {
                requests.removeAll { it.id == event.request.id }
                requests.add(event.request)
            }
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
        val say = unconfirmed
        if (say != null && turn >= unconfirmedTurn) {
            unconfirmed = null
        } else if (say != null && isCatchingUp) {
            // It got lost together with the connection.
            say(say)
        }
        isCatchingUp = false
        update()
    }

    private fun showLine(line: CallLine) {
        val at = lines.indexOfLast { it.id == line.id }
        if (at >= 0) lines[at] = line else lines.add(line)
    }

    // The voice

    private fun play(event: CallEvent.Sound) {
        val output = sound
        if (event.turn < turn || onHold || output == null) return
        output.play(event.pcm)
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
            try {
                heard = input.listen(choice.language ?: audio.language, ::showHearing)
            } finally {
                val wasHearing = hearing.isNotEmpty()
                hearing = ""
                if (wasHearing && heard !is Heard.Words) link.send(CallCommand.Hearing(false))
            }
            when (heard) {
                is Heard.Words -> {
                    problem = null
                    say(CallCommand.Say(heard.text))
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
        if (hearing.isEmpty()) link.send(CallCommand.Hearing(true))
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
        hostState = next
        waitingForSilence?.cancel()
        isPlaying = false
        sound?.stopPlaying()
        update()
    }

    internal companion object {
        /** What the room and a Bluetooth speaker still play after the last sample. */
        val ECHO = 250.milliseconds
        val LISTEN_AGAIN = 300.milliseconds
        val AFTER_FAILURE = 1.seconds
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
