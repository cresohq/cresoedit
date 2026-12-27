package dev.creso.edit

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import dev.creso.edit.platform.CallSound
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Plays 16-bit mono sound that arrives in pieces. Used from the main thread, writes on another. */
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

    /** Where the last sound ends. After it, there is only silence. */
    private var soundEnd = 0
    private var isClosed = false

    init {
        track.play()
        scope.launch(Dispatchers.IO) {
            for (piece in pieces) {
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

    fun stop() {
        synchronized(lock) {
            if (isClosed) return
            round += 1
            writtenFrames = 0
            soundEnd = 0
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
