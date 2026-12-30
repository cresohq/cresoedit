package dev.creso.edit.call

import dev.creso.edit.platform.Heard
import kotlin.test.Test
import kotlin.test.assertEquals

class SpokenPartsTest {
    private val shown = mutableListOf<String>()
    private val parts = SpokenParts(shown::add)

    @Test
    fun aSentenceGoesOnWithAnotherMicrophone() {
        parts.heard("run the")
        parts.cut()
        // Nothing was said to this one.
        parts.cut()
        parts.heard("tests")
        assertEquals(listOf("run the", "run the tests"), shown)
        assertEquals(Heard.Words("run the tests", isRecorded = true), parts.end(Heard.Words("tests", isRecorded = true)))
    }

    @Test
    fun whatWasSaidIsKeptWhenNothingFollows() {
        parts.heard("run the tests")
        parts.cut()
        for (last in listOf(Heard.Nothing, Heard.Failed("broken"))) {
            assertEquals(Heard.Words("run the tests", isRecorded = true), parts.end(last))
        }
    }

    @Test
    fun aSentenceIsOnlyRecordedWhenAllOfItIs() {
        parts.isRecorded = false
        parts.heard("run the")
        parts.cut()
        parts.isRecorded = true
        assertEquals(Heard.Words("run the tests"), parts.end(Heard.Words("tests", isRecorded = true)))
        assertEquals(Heard.Words("run the"), parts.end(Heard.Nothing))
    }

    @Test
    fun aSentenceOfOneMicrophoneStaysAsItIs() {
        for (heard in listOf(Heard.Nothing, Heard.Failed("broken"), Heard.Words("yes"))) assertEquals(heard, parts.end(heard))
    }
}
