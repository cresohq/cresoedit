package dev.creso.edit.call

/**
 * What a player wrote since it started, in frames: sound, and the silence it adds when it runs out of sound.
 * Tells how much of the sound was heard. Not safe for several threads.
 */
class WrittenSound {
    private class Silence(val start: Long, var end: Long)

    private val silences = mutableListOf<Silence>()

    /** Everything that was written. */
    var frames = 0L
        private set

    /** Where the last sound ends. After it, there is only silence. */
    var soundEnd = 0L
        private set

    fun add(count: Int, isSound: Boolean) {
        val start = frames
        frames += count
        if (isSound) {
            soundEnd = frames
            return
        }
        val last = silences.lastOrNull()
        if (last?.end == start) last.end = frames else silences += Silence(start, frames)
    }

    /** How many frames of sound were heard once the player is at [position]. */
    fun heard(position: Long): Long {
        val reached = position.coerceIn(0, soundEnd)
        return reached - silences.sumOf { (minOf(it.end, reached) - it.start).coerceAtLeast(0) }
    }

    fun clear() {
        silences.clear()
        frames = 0
        soundEnd = 0
    }
}
