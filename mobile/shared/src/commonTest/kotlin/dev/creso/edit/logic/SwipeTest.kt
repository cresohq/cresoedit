package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse

class SwipeTest {
    private val button = 88f
    private val width = 360f
    private val rules = SwipeRules(button, flickSpeed = 400f)

    private fun reveal(start: Float, dx: Float, canMark: Boolean = true) = rules.reveal(start, dx, width, canMark)

    @Test
    fun theRowFollowsTheFingerWithinItsWidth() {
        assertEquals(50f, reveal(0f, -50f))
        assertEquals(width, reveal(button, -900f))
        assertEquals(-50f, reveal(0f, 50f))
        assertEquals(-width, reveal(0f, 900f))
        assertEquals(0f, reveal(0f, 50f, canMark = false), "nothing to reveal without the mark button")
    }

    @Test
    fun anOpenRowStopsAtClosedOnBothSides() {
        assertEquals(0f, reveal(button, 200f))
        assertEquals(0f, reveal(-button, -200f))
        assertEquals(-width, reveal(-button, 900f))
    }

    @Test
    fun lettingGoClosesOpensOrActsDependingOnTheDistance() {
        for (side in listOf(1f, -1f)) {
            assertEquals(SwipeEnd.Closed, rules.settle(20f * side, width, 0f))
            assertEquals(SwipeEnd.Open, rules.settle(60f * side, width, 0f))
            assertEquals(SwipeEnd.Commit, rules.settle(220f * side, width, 0f))
        }
        assertFalse(rules.commits(80f, 100f), "a narrow row still shows the button first")
    }

    @Test
    fun aFlickDecidesByItsDirectionAndNeverActsAfterAShortSwipe() {
        assertEquals(SwipeEnd.Open, rules.settle(20f, width, -1000f))
        assertEquals(SwipeEnd.Closed, rules.settle(220f, width, 1000f))
        assertEquals(SwipeEnd.Open, rules.settle(-20f, width, 1000f))
        assertEquals(SwipeEnd.Closed, rules.settle(-220f, width, -1000f))
        assertEquals(SwipeEnd.Closed, rules.settle(0f, width, 1000f))
    }
}
