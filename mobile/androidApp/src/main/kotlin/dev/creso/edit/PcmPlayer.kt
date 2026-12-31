package dev.creso.edit

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import dev.creso.edit.call.UnplayedSound
import dev.creso.edit.platform.CallSound
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Plays 16-bit mono sound that arrives in pieces. Used from the main thread, writes on another. It counts as
 * playing until it is closed, also in silence: the system would turn off the microphone of a Bluetooth headset.
 */
internal class PcmPlayer(attributes: AudioAttributes, scope: CoroutineScope) {
    private class Piece(val pcm: ByteArray, val round: Int)

    private val format = AudioFormat.Builder().setSampleRate(CallSound.SAMPLE_RATE)
        .setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build()
    private val bufferBytes = maxOf(
        SLICE_BYTES * 2,
        AudioTrack.getMinBufferSize(CallSound.SAMPLE_RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT),
    )
    private val track = AudioTrack.Builder().setAudioAttributes(attributes).setAudioFormat(format)
        .setTransferMode(AudioTrack.MODE_STREAM).setBufferSizeInBytes(bufferBytes).build()
    private val pieces = Channel<Piece>(Channel.UNLIMITED)
    private val lock = Any()

    // All of these are guarded by `lock`.
    /** Grows with every [stop]; pieces of an earlier round are not played. */
    private var round = 0
    private var waiting = 0
    private var writtenFrames = 0
    private val unplayed = UnplayedSound(FRAME_BYTES)

    /** Where the last sound ends. After it, there is only silence. */
    private var soundEnd = 0
    private var isClosed = false

    init {
        track.play()
        scope.launch(Dispatchers.IO) {
            for (piece in pieces) {
                synchronized(lock) {
                    if (piece.round == round && !isClosed) {
                        unplayed.played(track.playbackHeadPosition)
                        unplayed.started(writtenFrames)
                    }
                }
                write(piece.pcm, piece.round, isSound = true)
                val isLast = synchronized(lock) {
                    waiting -= 1
                    waiting == 0
                }
                // The system starts to play when the buffer is full, so it needs more than a short sound.
                if (isLast) write(ByteArray(bufferBytes), piece.round, isSound = false)
            }
        }
    }

    fun play(pcm: ByteArray) {
        val piece = synchronized(lock) {
            waiting += 1
            unplayed.add(pcm)
            Piece(pcm, round)
        }
        pieces.trySend(piece)
    }

    private fun write(pcm: ByteArray, wanted: Int, isSound: Boolean) {
        var at = 0
        while (at < pcm.size) {
            if (synchronized(lock) { round != wanted || isClosed }) return
            val written = track.write(pcm, at, minOf(SLICE_BYTES, pcm.size - at))
            if (written <= 0) return
            at += written
            synchronized(lock) {
                if (round != wanted) return
                writtenFrames += written / FRAME_BYTES
                if (isSound) soundEnd = writtenFrames
            }
        }
    }

    /** Waits until everything was played, or until the system stopped playing. */
    suspend fun awaitSilence() {
        var last = -1
        var stuckFor = 0L
        while (true) {
            val (isWritten, end) = synchronized(lock) {
                if (isClosed) return
                (waiting == 0) to soundEnd
            }
            val position = track.playbackHeadPosition
            if (isWritten && position >= end) return
            stuckFor = if (position == last) stuckFor + CHECK_MS else 0
            if (stuckFor > STUCK_MS) return
            last = position
            delay(CHECK_MS)
        }
    }

    /** How many PCM bytes have actually been played so far. */
    fun playedBytes(): Long = synchronized(lock) {
        if (isClosed) return 0L
        val head = track.playbackHeadPosition.toLong() and 0xFFFFFFFFL
        head.coerceAtMost(soundEnd.toLong()) * FRAME_BYTES
    }

    /** Stops and returns what was not played yet. */
    fun takeRest(): List<ByteArray> {
        val rest = synchronized(lock) { if (isClosed) emptyList() else unplayed.rest(track.playbackHeadPosition) }
        stop()
        return rest
    }

    fun stop() {
        synchronized(lock) {
            if (isClosed) return
            round += 1
            writtenFrames = 0
            soundEnd = 0
            unplayed.clear()
            track.pause()
            track.flush()
            track.play()
        }
    }

    fun close() {
        stop()
        synchronized(lock) { isClosed = true }
        pieces.close()
        track.release()
    }

    private companion object {
        const val FRAME_BYTES = 2

        /** 20 ms. */
        const val SLICE_BYTES = CallSound.SAMPLE_RATE / 50 * FRAME_BYTES
        const val CHECK_MS = 20L
        const val STUCK_MS = 2_000L
    }
}
