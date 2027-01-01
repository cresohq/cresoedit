package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertEquals

class ListPlaceTest {
    private val rows = listOf("a", "b", "c", "d")

    @Test
    fun staysOnlyWhereFollowingTheFirstRowWouldHideOrMoveTheList() {
        val cases = listOf(
            Triple("nothing changed", rows, 0) to false,
            Triple("at the top, another chat moves there", listOf("c", "a", "b", "d"), 0) to true,
            Triple("at the top, a new chat", listOf("new", "a", "b", "c", "d"), 0) to true,
            Triple("further down, the first row moves to the top", listOf("c", "a", "b", "d"), 2) to true,
            Triple("further down, a row from below moves to the top", listOf("d", "a", "b", "c"), 2) to false,
            Triple("further down, a row from above moves to the top", listOf("b", "a", "c", "d"), 2) to false,
            Triple("further down, a new chat", listOf("new", "a", "b", "c", "d"), 2) to false,
            Triple("further down, the first row is gone", listOf("a", "b", "d"), 2) to false,
            Triple("another project", listOf("x", "y"), 2) to false,
        )
        for ((case, expected) in cases) {
            val (name, new, first) = case
            assertEquals(expected, staysInPlace(rows, new, first), name)
        }
    }
}
