package dev.creso.edit.logic

/** Maps played PCM byte offsets back to the 0-based sentence currently being heard. */
class PlaybackProgress {
    private data class PassageMark(
        val startSentence: Int,
        val weights: List<Int>,
        val byteStart: Long,
        var byteEnd: Long? = null,
    )

    private val marks = mutableListOf<PassageMark>()
    private var receivedBytes = 0L

    /** Notes that the next sound belongs to a passage starting at [startSentence]. */
    fun mark(startSentence: Int, weights: List<Int>) {
        marks.lastOrNull()?.let { it.byteEnd = receivedBytes }
        marks += PassageMark(startSentence, weights, receivedBytes)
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
        val totalWeight = mark.weights.fold(0L) { sum, weight -> sum + weight.coerceAtLeast(1).toLong() }
        val end = mark.byteEnd
        val totalBytes = if (end != null) {
            (end - mark.byteStart).coerceAtLeast(0L)
        } else {
            val estimated = totalWeight * ESTIMATED_BYTES_PER_WEIGHT
            (receivedBytes - mark.byteStart).coerceAtLeast(estimated)
        }
        if (totalBytes <= 0L || totalWeight <= 0L) return mark.startSentence
        val inPassage = (playedBytes - mark.byteStart).coerceIn(0L, totalBytes)
        val target = (inPassage * totalWeight) / totalBytes
        var covered = 0L
        for ((offset, weight) in mark.weights.withIndex()) {
            covered += weight.coerceAtLeast(1).toLong()
            if (covered > target) return mark.startSentence + offset
        }
        return mark.startSentence + mark.weights.lastIndex
    }

    private companion object {
        /** Approximate PCM bytes (48 000 B/s) per spoken-length unit (~15/s). */
        const val ESTIMATED_BYTES_PER_WEIGHT = 3_200L
    }
}
