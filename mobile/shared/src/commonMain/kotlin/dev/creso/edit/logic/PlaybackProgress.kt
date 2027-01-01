package dev.creso.edit.logic

/**
 * Maps played PCM byte offsets back to the 0-based sentence currently being heard. The computer makes several
 * sentences at once, and where each of them begins is only an estimate: in doubt, it is the earlier one.
 */
class PlaybackProgress {
    private data class PassageMark(
        val startSentence: Int,
        val weights: List<Int>,
        val tempo: Int,
        val byteStart: Long,
        var byteEnd: Long? = null,
    ) {
        val totalWeight: Long = weights.sumOf { it.coerceAtLeast(1).toLong() }
        val bytes: Long get() = ((byteEnd ?: byteStart) - byteStart).coerceAtLeast(0L)
    }

    private val marks = mutableListOf<PassageMark>()
    private var receivedBytes = 0L

    /** Whether the computer tells where its sound is in the reply. Older ones do not, and always read all of it. */
    val isKnown: Boolean get() = marks.isNotEmpty()

    /** Notes that the next sound belongs to a passage starting at [startSentence], spoken at [tempo] percent. */
    fun mark(startSentence: Int, weights: List<Int>, tempo: Int) {
        finishStream()
        marks += PassageMark(startSentence, weights, tempo.coerceAtLeast(1), receivedBytes)
    }

    /** Notes that [bytes] of PCM arrived from the computer. */
    fun sound(bytes: Int) {
        if (bytes > 0) receivedBytes += bytes.toLong()
    }

    /** Notes that the computer finished sending all sound for this reply. */
    fun finishStream() {
        marks.lastOrNull()?.let { it.byteEnd = receivedBytes }
    }

    /** Estimates the 0-based sentence index currently heard at [playedBytes]. */
    fun sentenceAt(playedBytes: Long): Int? {
        val mark = marks.lastOrNull { it.byteStart <= playedBytes } ?: marks.firstOrNull() ?: return null
        if (mark.weights.size <= 1) return mark.startSentence
        val totalWeight = mark.totalWeight
        val end = mark.byteEnd
        val totalBytes = if (end != null) {
            (end - mark.byteStart).coerceAtLeast(0L)
        } else {
            (receivedBytes - mark.byteStart).coerceAtLeast(totalWeight * bytesPerWeight(mark))
        }
        if (totalBytes <= 0L || totalWeight <= 0L) return mark.startSentence
        val inPassage = (playedBytes - mark.byteStart - UNCERTAIN_BYTES).coerceIn(0L, totalBytes)
        val target = (inPassage * totalWeight) / totalBytes
        var covered = 0L
        for ((offset, weight) in mark.weights.withIndex()) {
            covered += weight.coerceAtLeast(1).toLong()
            if (covered > target) return mark.startSentence + offset
        }
        return mark.startSentence + mark.weights.lastIndex
    }

    /** Sound per spoken length while [mark] is still being made, rather too much than too little. */
    private fun bytesPerWeight(mark: PassageMark): Long {
        val before = marks.lastOrNull { it.byteEnd != null && it.tempo == mark.tempo } ?: return MOST_BYTES_PER_WEIGHT * 100 / mark.tempo
        return before.bytes / before.totalWeight.coerceAtLeast(1) * 11 / 10
    }

    private companion object {
        /** PCM bytes (48 000 a second) per spoken length. The voice of CresoEdit needs 2 900 to 3 850, depending on the language. */
        const val MOST_BYTES_PER_WEIGHT = 4_200L

        /** One second: how far the estimate within a passage is off. */
        const val UNCERTAIN_BYTES = 48_000L
    }
}
