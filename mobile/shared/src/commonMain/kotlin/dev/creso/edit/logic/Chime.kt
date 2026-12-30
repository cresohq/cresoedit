package dev.creso.edit.logic

import kotlin.math.PI
import kotlin.math.exp
import kotlin.math.sin

/** Two short rising tones that call the user back to the chat: 24 kHz mono, 16-bit little-endian. */
object Chime {
    private const val RATE = 24_000
    private const val TONE_SECONDS = 0.18
    private const val LOUDNESS = 0.25
    private val TONES = listOf(659.3, 880.0)

    val PCM: ByteArray by lazy { TONES.map { tone(it, TONE_SECONDS) }.reduce(ByteArray::plus) }

    /** A tone that fades out. */
    internal fun tone(hertz: Double, seconds: Double): ByteArray {
        val samples = (RATE * seconds).toInt()
        val pcm = ByteArray(samples * 2)
        for (at in 0 until samples) {
            val time = at.toDouble() / RATE
            // Without a start from silence it would click.
            val attack = (time / 0.005).coerceAtMost(1.0)
            val fade = exp(-4 * time / seconds) * (1 - at.toDouble() / samples)
            val value = (sin(2 * PI * hertz * time) * attack * fade * LOUDNESS * Short.MAX_VALUE).toInt()
            pcm[2 * at] = value.toByte()
            pcm[2 * at + 1] = (value shr 8).toByte()
        }
        return pcm
    }
}
