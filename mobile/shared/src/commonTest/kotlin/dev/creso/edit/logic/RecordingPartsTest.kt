package dev.creso.edit.logic

import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertSame
import kotlin.test.assertTrue

class RecordingPartsTest {
    private val second = 32_000

    private fun noise(seconds: Int) = ByteArray(seconds * second) { if (it % 2 == 0) (it / 2 % 100).toByte() else 0x10 }

    private fun ByteArray.silence(at: Double) = fill(0, (at * second).toInt(), ((at + 0.4) * second).toInt())

    private fun joined(parts: List<ByteArray>) = parts.fold(ByteArray(0)) { all, part -> all + part }

    @Test
    fun whatFitsIsNotCut() {
        val recording = noise(310)
        assertSame(recording, recordingParts(recording, 310).single())
        assertEquals(0, recordingParts(ByteArray(0), 310).single().size)
    }

    @Test
    fun aLongerRecordingIsCutWhereItIsQuiet() {
        val recording = noise(600).apply {
            // Too early: then two parts would not be enough.
            silence(285.0)
            silence(301.0)
        }
        val parts = recordingParts(recording, 310)
        assertEquals(2, parts.size)
        assertContentEquals(recording, joined(parts))
        assertTrue(parts.first().size.toDouble() / second in 301.0..301.4)
    }

    @Test
    fun everyPartFitsAndNothingIsLost() {
        for (size in listOf(311 * second, 600 * second, 620 * second, 620 * second + 2, 900 * second)) {
            val recording = noise(size / second + 1).copyOf(size)
            val parts = recordingParts(recording, 310)
            assertContentEquals(recording, joined(parts), "$size bytes")
            assertEquals((size - 1) / (310 * second) + 1, parts.size, "$size bytes")
            assertTrue(parts.all { it.size in 2..310 * second && it.size % 2 == 0 }, "$size bytes: ${parts.map { it.size }}")
        }
    }
}
