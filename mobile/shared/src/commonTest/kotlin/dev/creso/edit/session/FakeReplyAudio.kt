package dev.creso.edit.session

import dev.creso.edit.api.ReadAloudConnection
import dev.creso.edit.api.ReadAloudEvent
import dev.creso.edit.api.ReadAloudReason
import dev.creso.edit.platform.ReplyAudio
import dev.creso.edit.platform.ReplySound
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first

/** The loudspeaker of a made-up phone. */
internal class FakeReplyAudio : ReplyAudio {
    val sounds = mutableListOf<FakeReplySound>()

    override fun start(onInterrupted: () -> Unit): ReplySound = FakeReplySound(onInterrupted).also(sounds::add)
}

internal class FakeReplySound(val interrupt: () -> Unit) : ReplySound {
    val played = mutableListOf<Byte>()

    /** A closed player knows nothing any more, like that of Android. */
    override var playedBytes: Long = 0L
        get() = if (isClosed) 0L else field
    val isSilent = MutableStateFlow(false)
    var isClosed = false
        private set

    override fun play(pcm: ByteArray) {
        check(!isClosed) { "plays after its end" }
        played.addAll(pcm.toList())
    }

    override suspend fun awaitSilence() {
        isSilent.first { it }
    }

    override fun close() {
        isClosed = true
    }
}

/** The computer's side of one reading. */
internal class FakeReading(val path: String) : ReadAloudConnection {
    private val events = Channel<ReadAloudEvent>(Channel.UNLIMITED)
    var isClosed = false
        private set

    fun at(sentence: Int, weights: List<Int> = emptyList()) {
        events.trySend(ReadAloudEvent.At(sentence, weights, tempo = 100))
    }

    fun sound(vararg bytes: Byte) {
        events.trySend(ReadAloudEvent.Sound(bytes))
    }

    fun end(reason: ReadAloudReason, message: String? = null) {
        events.trySend(ReadAloudEvent.Ended(reason, message))
    }

    /** The network ends it. */
    fun drop() {
        events.close()
    }

    override suspend fun receive(): ReadAloudEvent? = events.receiveCatching().getOrNull()

    override fun close() {
        isClosed = true
        events.close()
    }
}
