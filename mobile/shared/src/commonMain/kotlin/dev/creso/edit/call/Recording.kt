package dev.creso.edit.call

/**
 * The sound of one utterance on its way to the computer. Nothing is sent before the phone understood a
 * word; then [send] also gets what was recorded shortly before. Pieces are 16 kHz mono PCM with 16-bit
 * little-endian samples.
 */
internal class Recording(private val send: (ByteArray) -> Unit) {
    private val early = ArrayDeque<ByteArray>()
    private var earlyBytes = 0

    /** Whether the user speaks, and the computer gets the sound. */
    var isSending = false
        private set

    fun add(pcm: ByteArray) {
        if (isSending) return send(pcm)
        early.addLast(pcm)
        earlyBytes += pcm.size
        while (earlyBytes > EARLY_BYTES) earlyBytes -= early.removeFirst().size
    }

    /** The phone understood something. */
    fun begin() {
        if (isSending) return
        isSending = true
        early.forEach(send)
        early.clear()
    }

    companion object {
        const val SAMPLE_RATE = 16_000

        /** Six seconds: the first word can take that long to come back from a slow recognition. */
        const val EARLY_BYTES = SAMPLE_RATE * 2 * 6
    }
}

/** Turns the samples of a microphone, from -1 to 1, into what [Recording] takes. */
internal class Downsampler(private val rate: Double) {
    private var sum = 0f
    private var count = 0

    /** Samples of the result that are due, in units of `1 / rate` seconds. */
    private var due = 0.0

    fun convert(samples: Int, sample: (Int) -> Float): ByteArray {
        val pcm = ByteArray(((samples * Recording.SAMPLE_RATE / rate).toInt() + 2) * 2)
        var size = 0
        for (at in 0 until samples) {
            sum += sample(at)
            count += 1
            due += Recording.SAMPLE_RATE
            if (due < rate) continue
            due -= rate
            val value = (sum / count * 32_767f).toInt().coerceIn(-32_768, 32_767)
            pcm[size] = value.toByte()
            pcm[size + 1] = (value shr 8).toByte()
            size += 2
            sum = 0f
            count = 0
        }
        return pcm.copyOf(size)
    }
}
