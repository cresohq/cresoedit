package dev.creso.edit.logic

/** The tallest of [heights] that fits into [space], or null when none does. */
fun tallestFitting(space: Int, vararg heights: Int): Int? = heights.filter { it in 1..space }.maxOrNull()
