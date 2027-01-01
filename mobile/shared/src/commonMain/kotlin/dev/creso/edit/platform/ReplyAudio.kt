package dev.creso.edit.platform

/** Plays the replies that the computer reads aloud. Used from the main thread. */
interface ReplyAudio {
    /**
     * Takes over the sound of the phone until the result is closed. [onInterrupted] is called when
     * something else needs it, or when the headphones are gone.
     */
    fun start(onInterrupted: () -> Unit): ReplySound
}

/** The sound of one reply. */
interface ReplySound {
    /** How many bytes of what [play] got were heard so far. Ask before [close]. */
    val playedBytes: Long

    /** Plays [pcm] after what is playing already: 24 kHz mono, 16-bit little-endian. */
    fun play(pcm: ByteArray)

    /** Waits until nothing is left to play. */
    suspend fun awaitSilence()

    /** Is silent at once, whatever was not played yet. */
    fun close()
}
