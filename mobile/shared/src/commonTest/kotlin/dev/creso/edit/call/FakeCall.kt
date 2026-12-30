package dev.creso.edit.call

import dev.creso.edit.api.CallCommand
import dev.creso.edit.api.CallConnection
import dev.creso.edit.api.CallEvent
import dev.creso.edit.api.CallMessage
import dev.creso.edit.api.CallRecording
import dev.creso.edit.api.CallState
import dev.creso.edit.platform.CallAudio
import dev.creso.edit.platform.CallAudioEvent
import dev.creso.edit.platform.CallSound
import dev.creso.edit.platform.Heard
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlin.time.Instant

/** A phone whose ears and voice are the test. */
internal class FakeCallAudio : CallAudio {
    override val language = "de-DE"
    var refusal: String? = null
    val sounds = mutableListOf<FakeCallSound>()
    val sound: FakeCallSound get() = sounds.last()

    override suspend fun prepare(): String? = refusal

    override fun start(onEvent: (CallAudioEvent) -> Unit): CallSound = FakeCallSound(onEvent).also(sounds::add)
}

internal class FakeCallSound(val emit: (CallAudioEvent) -> Unit) : CallSound {
    private var ear: CompletableDeferred<Heard>? = null
    private var onText: (String) -> Unit = {}
    private var onSound: (ByteArray) -> Unit = {}

    /** Milliseconds of sound that are not played yet. */
    private var left = 0L
    var languages = mutableListOf<String>()
    var played = 0
    var isClosed = false
    var resumed = 0

    /** What the phone showed outside of the app. */
    val shown = mutableListOf<Pair<CallStatus, Instant?>>()

    /** Milliseconds until the microphone is open. */
    var opening = 0L
    val isListening: Boolean get() = ear != null

    fun hears(text: String) = onText(text)

    fun records(vararg pcm: Byte) = onSound(pcm)

    fun ends(heard: Heard) {
        checkNotNull(ear) { "nobody listens" }.complete(heard)
    }

    fun says(text: String) {
        hears(text)
        ends(Heard.Words(text))
    }

    override suspend fun listen(language: String, onReady: (Boolean) -> Unit, onText: (String) -> Unit, onSound: (ByteArray) -> Unit): Heard {
        check(ear == null) { "two ears" }
        val current = CompletableDeferred<Heard>()
        ear = current
        this.onText = onText
        this.onSound = onSound
        languages.add(language)
        try {
            delay(opening)
            onReady(true)
            return current.await()
        } finally {
            ear = null
        }
    }

    override fun play(pcm: ByteArray) {
        played += 1
        left += pcm.size
    }

    override suspend fun awaitSilence() {
        while (left > 0) {
            delay(1)
            left -= 1
        }
    }

    override fun resume() {
        resumed += 1
    }

    override fun stopPlaying() {
        left = 0
    }

    override fun show(status: CallStatus, since: Instant?) {
        check(!isClosed) { "shown after its end" }
        shown.add(status to since)
    }

    override fun close() {
        isClosed = true
    }
}

/** One end of a call whose other end is the test. */
internal class FakeCallConnection : CallConnection {
    private val events = Channel<CallEvent>(Channel.UNLIMITED)
    val sent = mutableListOf<CallCommand>()

    /** The sound it got from the user. */
    val recorded = mutableListOf<Byte>()
    var answersPings = true
    var isClosed = false
        private set

    /** What was sent, without the pings. */
    val said: List<CallCommand> get() = sent.filter { it != CallCommand.Ping }

    fun emit(event: CallEvent) {
        events.trySend(event)
    }

    fun state(turn: Long, state: CallState, working: Boolean = false) = emit(CallEvent.State(turn, state, working))

    fun start(turn: Long = 0, state: CallState = CallState.Listening, call: String = "call-1", takesSound: Boolean = false) {
        emit(CallEvent.Started(call, "Codex", "serena", listOf("serena", "ryan"), takesSound))
        state(turn, state)
    }

    fun drop() {
        events.close()
    }

    override suspend fun receive(): CallEvent? = events.receiveCatching().getOrNull()

    override suspend fun send(message: CallMessage): Boolean {
        if (isClosed) return false
        when (message) {
            is CallCommand -> sent.add(message)
            is CallRecording -> recorded.addAll(message.pcm.toList())
        }
        if (message == CallCommand.Ping && answersPings) emit(CallEvent.Pong)
        if (message == CallCommand.HangUp) drop()
        return true
    }

    override fun close() {
        isClosed = true
        events.close()
    }
}
