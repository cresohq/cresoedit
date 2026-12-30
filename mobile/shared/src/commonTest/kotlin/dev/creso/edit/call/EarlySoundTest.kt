package dev.creso.edit.call

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class EarlySoundTest {
    /** A backlog with ten bytes per second. */
    private fun backlog(vararg pieces: Int) = SoundBacklog(10).apply { pieces.forEach { add(piece(it)) } }

    private fun piece(number: Int) = ByteArray(5) { number.toByte() }

    private fun SoundBacklog.rest(): List<Int> = generateSequence { next() }.map { it.first().toInt() }.toList()

    @Test
    fun whatWasSaidEarlyComesInOrder() {
        val backlog = backlog(1, 2, 3)
        assertEquals(1, backlog.next()?.first()?.toInt())
        backlog.add(piece(4))
        assertEquals(listOf(2, 3, 4), backlog.rest())
        assertNull(backlog.next())
    }

    @Test
    fun anotherRecognitionGetsTheLastSecondAgain() {
        val backlog = backlog(1, 2, 3, 4, 5)
        repeat(4) { backlog.next() }
        backlog.rewind()
        assertEquals(listOf(3, 4, 5), backlog.rest())
    }

    @Test
    fun aRecognitionThatNeverComesDoesNotFillTheMemory() {
        val backlog = backlog(*IntArray(50) { it })
        assertEquals((30..49).toList(), backlog.rest())
    }

    @Test
    fun silenceDoesNotCountAgainstARecognitionThatWorks() {
        val early = EarlySound()
        early.ended(withWords = false)
        assertTrue(early.isWorthTrying)
        early.ended(withWords = true)
        repeat(9) { early.ended(withWords = false) }
        early.failed()
        assertTrue(early.isWorthTrying)
    }

    @Test
    fun aRecognitionThatIsDeafToItUsesTheMicrophone() {
        val early = EarlySound()
        repeat(2) {
            assertTrue(early.isWorthTrying)
            early.failed()
            assertFalse(early.isWorthTrying)
            assertFalse(early.isDeaf)
            early.endedWithout(withWords = true)
        }
        assertTrue(early.isDeaf)
        assertFalse(early.isWorthTrying)
        early.endedWithout(withWords = false)
        assertFalse(early.isWorthTrying)
    }
}
