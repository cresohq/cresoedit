package dev.creso.edit.call

/**
 * What the microphone recorded and the speech recognition did not get yet. The recognition needs up
 * to a second to start; what the user says meanwhile waits here. Not safe for several threads.
 */
class SoundBacklog(private val bytesPerSecond: Int) {
    private val pieces = ArrayDeque<ByteArray>()
    private var bytes = 0

    /** How many of [pieces] were taken. They are kept for [rewind]. */
    private var taken = 0

    fun add(pcm: ByteArray) {
        pieces.addLast(pcm)
        bytes += pcm.size
        while (bytes > LONGEST_SECS * bytesPerSecond) dropFirst()
    }

    /** The next piece, or `null` when there is none yet. */
    fun next(): ByteArray? = pieces.getOrNull(taken)?.also {
        taken += 1
        while (taken > 0 && bytesTaken() - pieces.first().size >= bytesPerSecond) dropFirst()
    }

    /**
     * Another recognition takes over. It also gets the last second its predecessor had, because the
     * user may have started to speak just when that one gave up.
     */
    fun rewind() {
        taken = 0
    }

    private fun bytesTaken() = pieces.take(taken).sumOf { it.size }

    private fun dropFirst() {
        bytes -= pieces.removeFirst().size
        if (taken > 0) taken -= 1
    }

    private companion object {
        const val LONGEST_SECS = 10
    }
}

/**
 * Decides whether the speech recognition gets the sound from the app, which loses no words, or uses
 * the microphone itself. Not every recognition can do the former, and none says so.
 */
class EarlySound {
    private var works = false

    /** Times in a row it understood nothing in the sound of the app. */
    private var misses = 0

    /** Times it understood something only with the microphone. */
    private var wordsWithout = 0

    /** It understands the user, but not in the sound of the app. */
    val isDeaf: Boolean get() = !works && wordsWithout >= ENOUGH_WITHOUT

    val isWorthTrying: Boolean get() = works || (misses < MOST_MISSES && !isDeaf)

    /** The recognition ended with the sound of the app. */
    fun ended(withWords: Boolean) {
        if (withWords) works = true else misses += 1
    }

    /** The recognition refused or ignored the sound of the app. */
    fun failed() {
        if (!works) misses = MOST_MISSES
    }

    /** The recognition ended after it used the microphone itself. */
    fun endedWithout(withWords: Boolean) {
        misses = 0
        if (withWords) wordsWithout += 1
    }

    private companion object {
        /** A user who says nothing looks the same as a recognition that hears nothing. */
        const val MOST_MISSES = 2
        const val ENOUGH_WITHOUT = 2
    }
}
