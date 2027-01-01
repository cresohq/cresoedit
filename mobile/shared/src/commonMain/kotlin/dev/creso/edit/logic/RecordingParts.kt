package dev.creso.edit.logic

import kotlin.math.abs

private const val BYTES_PER_SECOND = 16_000 * 2
private const val STEP_BYTES = BYTES_PER_SECOND / 10

/** How far before the end of a part it may be cut. */
private const val SEARCH_SECONDS = 30

/**
 * Cuts a recording of 16 kHz mono PCM for a computer that takes no more than [seconds] at once. It is cut in the
 * quietest fifth of a second near the end of a part, so that no word is torn apart. Nothing gets lost.
 */
internal fun recordingParts(pcm: ByteArray, seconds: Int): List<ByteArray> {
    val most = maxOf(seconds, 1) * BYTES_PER_SECOND
    if (pcm.size <= most) return listOf(pcm)
    val parts = mutableListOf<ByteArray>()
    var start = 0
    while (pcm.size - start > most) {
        // Not so early that one more part is needed.
        val partsAfter = (pcm.size - start - 1) / most
        val earliest = maxOf(start + most - SEARCH_SECONDS * BYTES_PER_SECOND, pcm.size - partsAfter * most, start + STEP_BYTES)
        val end = quietest(pcm, earliest, start + most)
        parts += pcm.copyOfRange(start, end)
        start = end
    }
    return parts + pcm.copyOfRange(start, pcm.size)
}

/** A place from [from] to [to] with the least sound around it, or [to]. All of them are whole samples. */
private fun quietest(pcm: ByteArray, from: Int, to: Int): Int {
    var best = to
    var least = Long.MAX_VALUE
    var before = Long.MAX_VALUE
    for (place in from - from % 2..to step STEP_BYTES) {
        val after = loudness(pcm, place, minOf(place + STEP_BYTES, pcm.size))
        if (before != Long.MAX_VALUE && before + after < least) {
            least = before + after
            best = place
        }
        before = after
    }
    return best
}

private fun loudness(pcm: ByteArray, from: Int, to: Int): Long {
    var sum = 0L
    for (at in from until to - 1 step 2) {
        sum += abs((pcm[at + 1].toInt() shl 8) or (pcm[at].toInt() and 0xFF))
    }
    return sum
}
