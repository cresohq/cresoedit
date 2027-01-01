package dev.creso.edit.session

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Job
import kotlin.math.log10
import kotlin.math.sqrt
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

/** What the user said for one message, until its text is in the message field. It only exists in memory. */
class Take internal constructor() {
    enum class Stage {
        Recording,

        /** The computer writes it down. */
        Writing,

        /** It waits for the user, see [problem]. */
        Kept,
    }

    var stage by mutableStateOf(Stage.Recording)
        private set

    /** Why there is no text yet, once it is [Stage.Kept]. */
    var problem by mutableStateOf<String?>(null)
        private set

    /** How loud the last moments were, from 0 to 1, the newest last. */
    val levels = mutableStateListOf<Float>()

    private val pieces = mutableListOf<ByteArray>()
    private var bytes by mutableIntStateOf(0)
    internal var writing: Job? = null

    val length: Duration get() = 1.seconds * (bytes.toDouble() / BYTES_PER_SECOND)
    val isFull: Boolean get() = bytes >= MOST_BYTES

    /** Time left before the recording ends by itself, once that is near. */
    val timeLeft: Duration? get() = (LONGEST - length).takeIf { it <= WARN_BEFORE }?.coerceAtLeast(Duration.ZERO)

    internal fun add(pcm: ByteArray) {
        val fits = if (pcm.size <= MOST_BYTES - bytes) pcm else pcm.copyOf(MOST_BYTES - bytes)
        if (fits.isEmpty()) return
        pieces.add(fits)
        bytes += fits.size
        if (levels.size >= SHOWN_LEVELS) levels.removeAt(0)
        levels.add(loudness(fits))
    }

    internal fun sound(): ByteArray {
        val all = ByteArray(bytes)
        var at = 0
        for (piece in pieces) {
            piece.copyInto(all, at)
            at += piece.size
        }
        return all
    }

    internal fun write() {
        stage = Stage.Writing
        problem = null
    }

    internal fun keep(reason: String) {
        stage = Stage.Kept
        problem = reason
    }

    companion object {
        /** Computers that take less at once get it in parts, see [Dictation.write]. */
        val LONGEST = 10.minutes
        private val WARN_BEFORE = 30.seconds
        private const val BYTES_PER_SECOND = 16_000 * 2
        private val MOST_BYTES = LONGEST.inWholeSeconds.toInt() * BYTES_PER_SECOND
        const val SHOWN_LEVELS = 60

        /** Quieter than this counts as silence, in decibels below the loudest sound. */
        private const val QUIET = -50f

        internal fun loudness(pcm: ByteArray): Float {
            val samples = pcm.size / 2
            if (samples == 0) return 0f
            var sum = 0.0
            for (at in 0 until samples) {
                val sample = ((pcm[2 * at + 1].toInt() shl 8) or (pcm[2 * at].toInt() and 0xFF)) / 32_768.0
                sum += sample * sample
            }
            val decibels = 20 * log10(sqrt(sum / samples).coerceAtLeast(1e-6))
            return (1 - decibels.toFloat() / QUIET).coerceIn(0f, 1f)
        }
    }
}
