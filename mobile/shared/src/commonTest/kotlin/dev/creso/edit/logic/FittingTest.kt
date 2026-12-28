package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class FittingTest {
    @Test
    fun takesTheTallestThatFits() {
        assertEquals(440, tallestFitting(500, 440, 290))
        assertEquals(440, tallestFitting(440, 440, 290))
        assertEquals(290, tallestFitting(400, 440, 290))
    }

    @Test
    fun nothingFitsIntoTooLittleSpaceOrBeforeTheFirstLayout() {
        assertNull(tallestFitting(200, 440, 290))
        assertNull(tallestFitting(500, 0, 0))
    }
}
