package dev.creso.edit

import android.annotation.SuppressLint
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Build
import android.os.ParcelFileDescriptor
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import androidx.annotation.RequiresApi
import dev.creso.edit.call.SoundBacklog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.ByteArrayOutputStream
import kotlin.concurrent.thread

/** Records until it is closed, and keeps what the speech recognition did not get yet. */
internal class Microphone private constructor(private val record: AudioRecord) : AutoCloseable {
    private val backlog = SoundBacklog(SAMPLE_RATE * FRAME_BYTES)

    private val recorded = Channel<ByteArray>(Channel.UNLIMITED)

    /** Everything that is recorded, a tenth of a second at a time, for one reader. */
    val sound: ReceiveChannel<ByteArray> get() = recorded

    @Volatile
    private var isClosed = false

    /** Whether anything but the silence of a microphone that is still being turned on was recorded. */
    @Volatile
    private var hasSound = false

    init {
        // Only this thread reads and releases `record`.
        thread(name = "call-microphone") {
            val tenth = ByteArrayOutputStream(TENTH_BYTES)
            while (!isClosed) {
                val pcm = ByteArray(PIECE_BYTES)
                val read = record.read(pcm, 0, pcm.size)
                if (read <= 0) break
                if (!hasSound) hasSound = (0 until read).any { pcm[it] != 0.toByte() }
                synchronized(backlog) { backlog.add(if (read == pcm.size) pcm else pcm.copyOf(read)) }
                tenth.write(pcm, 0, read)
                if (tenth.size() >= TENTH_BYTES) {
                    recorded.trySend(tenth.toByteArray())
                    tenth.reset()
                }
            }
            record.release()
            recorded.close()
        }
    }

    /** Waits until the sound comes from [device]. Returns `false` when it comes from somewhere else. */
    suspend fun awaitSoundOf(device: AudioDeviceInfo): Boolean {
        withTimeoutOrNull(LONGEST_START_MS) {
            while (!hasSound || !records(device)) delay(PIECE_MS)
        }
        return records(device)
    }

    private fun records(device: AudioDeviceInfo) = record.routedDevice?.type == device.type

    /** See [SoundBacklog.rewind]. */
    fun rewind() = synchronized(backlog) { backlog.rewind() }

    /** Writes everything to [pipe] as it is recorded. Returns when nobody reads it. */
    @RequiresApi(Build.VERSION_CODES.R)
    suspend fun feed(pipe: ParcelFileDescriptor) = withContext(Dispatchers.IO) {
        // A recognition that ignores the pipe would block a normal write forever.
        Os.fcntlInt(pipe.fileDescriptor, OsConstants.F_SETFL, OsConstants.O_NONBLOCK)
        while (true) {
            val pcm = synchronized(backlog) { backlog.next() }
            if (pcm == null) delay(PIECE_MS) else if (!write(pipe, pcm)) return@withContext
        }
    }

    @RequiresApi(Build.VERSION_CODES.R)
    private suspend fun write(pipe: ParcelFileDescriptor, pcm: ByteArray): Boolean {
        var at = 0
        var waited = 0L
        while (at < pcm.size) {
            try {
                at += Os.write(pipe.fileDescriptor, pcm, at, pcm.size - at)
                waited = 0
            } catch (full: ErrnoException) {
                if (full.errno != OsConstants.EAGAIN || waited >= PATIENCE_MS) return false
                delay(PIECE_MS)
                waited += PIECE_MS
            }
        }
        return true
    }

    override fun close() {
        isClosed = true
    }

    companion object {
        const val SAMPLE_RATE = 16_000
        private const val FRAME_BYTES = 2
        private const val PIECE_MS = 20L
        private const val PIECE_BYTES = SAMPLE_RATE / 50 * FRAME_BYTES
        private const val TENTH_BYTES = SAMPLE_RATE / 10 * FRAME_BYTES
        private const val PATIENCE_MS = 1_500L
        private const val LONGEST_START_MS = 1_500L

        /**
         * Starts to record, or returns `null` when the microphone is not available. Needs its permission.
         * [headset] is the microphone of a Bluetooth headset that is turned on, `null` lets the system choose.
         */
        @SuppressLint("MissingPermission")
        fun open(headset: AudioDeviceInfo? = null): Microphone? {
            val channel = AudioFormat.CHANNEL_IN_MONO
            val encoding = AudioFormat.ENCODING_PCM_16BIT
            val buffer = maxOf(AudioRecord.getMinBufferSize(SAMPLE_RATE, channel, encoding), PIECE_BYTES * 10)
            // The system does not use a headset with LE Audio for the other source.
            val source =
                if (headset == null) MediaRecorder.AudioSource.VOICE_RECOGNITION else MediaRecorder.AudioSource.VOICE_COMMUNICATION
            val record = try {
                AudioRecord(source, SAMPLE_RATE, channel, encoding, buffer)
            } catch (_: SecurityException) {
                return null
            }
            if (record.state == AudioRecord.STATE_INITIALIZED) {
                if (headset != null) record.preferredDevice = headset
                record.startRecording()
                if (record.recordingState == AudioRecord.RECORDSTATE_RECORDING) return Microphone(record)
            }
            record.release()
            return null
        }
    }
}
