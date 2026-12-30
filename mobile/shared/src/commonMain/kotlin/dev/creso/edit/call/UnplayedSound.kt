package dev.creso.edit.call

/**
 * What a player got and nobody heard yet, so another player can go on with it. Counts in frames of
 * [frameBytes] since the player started. Not safe for several threads.
 */
class UnplayedSound(private val frameBytes: Int) {
    private class Piece(val pcm: ByteArray) {
        /** The frame it starts with, once the player began to take it. */
        var start: Int? = null
    }

    private val pieces = ArrayDeque<Piece>()

    fun add(pcm: ByteArray) = pieces.addLast(Piece(pcm))

    /** The player takes the next piece from [frame] on. */
    fun started(frame: Int) {
        pieces.firstOrNull { it.start == null }?.start = frame
    }

    /** Everything before [frame] was played. */
    fun played(frame: Int) {
        while (true) {
            val first = pieces.firstOrNull() ?: return
            val start = first.start ?: return
            if (start + first.pcm.size / frameBytes > frame) return
            pieces.removeFirst()
        }
    }

    /** What is left when everything before [frame] was played. */
    fun rest(frame: Int): List<ByteArray> {
        played(frame)
        return pieces.map { piece ->
            val heard = piece.start?.let { (frame - it).coerceAtLeast(0) * frameBytes } ?: 0
            if (heard == 0) piece.pcm else piece.pcm.copyOfRange(heard, piece.pcm.size)
        }
    }

    fun clear() = pieces.clear()
}
