package dev.creso.edit.call

import kotlin.test.Test
import kotlin.test.assertEquals

class UnplayedSoundTest {
    /** Three pieces with two frames each, numbered from 1; the player took two, with ten frames of silence between them. */
    private val sound = UnplayedSound(2).apply {
        for (first in listOf(1, 3, 5)) add(byteArrayOf(first.toByte(), 0, (first + 1).toByte(), 0))
        started(0)
        started(12)
    }

    private fun rest(frame: Int) = sound.rest(frame).flatMap { pcm -> pcm.filterIndexed { at, _ -> at % 2 == 0 }.map { it.toInt() } }

    @Test
    fun anotherPlayerGoesOnWhereTheFirstOneStopped() {
        for ((frame, left) in listOf(0 to 1..6, 1 to 2..6, 2 to 3..6, 9 to 3..6, 13 to 4..6, 14 to 5..6, 99 to 5..6)) {
            assertEquals(left.toList(), rest(frame), "at frame $frame")
        }
    }

    @Test
    fun whatIsNotWantedAnyMoreIsForgotten() {
        sound.clear()
        assertEquals(emptyList(), rest(0))
    }
}
