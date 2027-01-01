package dev.creso.edit.call

import kotlin.test.Test
import kotlin.test.assertEquals

class WrittenSoundTest {
    @Test
    fun silenceBetweenTheSoundWasNotHeard() {
        val written = WrittenSound()
        written.add(100, isSound = true)
        // The next sound was late, twice.
        written.add(20, isSound = false)
        written.add(20, isSound = false)
        written.add(100, isSound = true)
        written.add(10, isSound = false)
        written.add(50, isSound = true)
        written.add(40, isSound = false)
        for ((position, heard) in listOf(0L to 0L, 60L to 60L, 100L to 100L, 130L to 100L, 150L to 110L, 245L to 200L, 300L to 250L, 340L to 250L)) {
            assertEquals(heard, written.heard(position), "at $position")
        }
        assertEquals(340L to 300L, written.frames to written.soundEnd)
        written.clear()
        assertEquals(0, written.heard(50))
    }
}
