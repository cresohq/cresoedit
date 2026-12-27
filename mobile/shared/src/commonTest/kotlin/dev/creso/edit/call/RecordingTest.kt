package dev.creso.edit.call

import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals

class RecordingTest {
    private val sent = mutableListOf<ByteArray>()
    private val recording = Recording(sent::add)

    @Test
    fun onlyTheLastSecondsBeforeTheFirstWordAreSent() {
        val second = Recording.EARLY_BYTES / 6
        for (number in 1..8) recording.add(ByteArray(second) { number.toByte() })
        assertEquals(0, sent.size)
        recording.begin()
        recording.begin()
        recording.add(byteArrayOf(9))
        assertEquals(listOf<Byte>(3, 4, 5, 6, 7, 8, 9), sent.map { it.first() })
    }

    @Test
    fun aMicrophoneIsSlowedDownWithoutLosingSamplesBetweenPieces() {
        val downsampler = Downsampler(48_000.0)
        val samples = floatArrayOf(0.5f, 0.5f, 0.5f, -1f, -1f, -1f, 0f)
        val first = downsampler.convert(4) { samples[it] }
        val second = downsampler.convert(3) { samples[4 + it] }
        assertContentEquals(byteArrayOf(-1, 63), first)
        assertContentEquals(byteArrayOf(1, -128), second)
    }

    @Test
    fun aRateThatDoesNotFitKeepsItsLength() {
        val downsampler = Downsampler(44_100.0)
        val bytes = (0 until 100).sumOf { downsampler.convert(441) { 0f }.size }
        assertEquals(Recording.SAMPLE_RATE * 2, bytes)
    }
}
