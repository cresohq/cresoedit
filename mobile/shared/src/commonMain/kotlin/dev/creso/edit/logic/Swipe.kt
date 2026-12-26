package dev.creso.edit.logic

import kotlin.math.abs

enum class SwipeEnd { Closed, Open, Commit }

/**
 * Swiping a chat row (`web/swipe_archive.js`): left archives, right marks. A short swipe reveals
 * the button, a long one acts at once. The offset ("reveal") is positive to the left.
 */
class SwipeRules(
    /** Width of the revealed button. */
    private val actionWidth: Float,
    /** Speed per second above which a flick decides, however short it was. */
    private val flickSpeed: Float,
) {
    /** The row's offset. A row that was open stops at closed, so the other side stays hidden. */
    fun reveal(start: Float, dx: Float, width: Float, canMark: Boolean): Float {
        val min = if (canMark && start <= 0) -width else 0f
        val max = if (start < 0) 0f else width
        return (start - dx).coerceIn(min, max)
    }

    /** Whether letting go at [reveal] acts without another tap. */
    fun commits(reveal: Float, width: Float): Boolean =
        abs(reveal) > actionWidth && abs(reveal) >= width * COMMIT_SHARE

    /** What happens after letting go; [velocity] is negative to the left. */
    fun settle(reveal: Float, width: Float, velocity: Float): SwipeEnd {
        val opening = if (reveal < 0) velocity else -velocity
        return when {
            opening < -flickSpeed -> SwipeEnd.Closed
            commits(reveal, width) -> SwipeEnd.Commit
            opening > flickSpeed && reveal != 0f -> SwipeEnd.Open
            abs(reveal) >= actionWidth / 2 -> SwipeEnd.Open
            else -> SwipeEnd.Closed
        }
    }

    private companion object {
        const val COMMIT_SHARE = 0.55f
    }
}
