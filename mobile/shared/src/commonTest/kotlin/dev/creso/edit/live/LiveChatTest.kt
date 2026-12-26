package dev.creso.edit.live

import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class LiveChatTest {
    private val ref = ChatRef("w", "c")
    private val chat = jsonObject("""{"text":"Hel"}""")
    private val sent = mutableListOf<JsonObject>()
    private val live = LiveChat { sent.add(it) }.apply { supported = true }

    private fun delta(watch: Int, seq: Int, patch: String) =
        jsonObject("""{"type":"chat_delta","watch":$watch,"seq":$seq,"patch":$patch}""")

    @Test
    fun followingNamesTheLoadedStateAndConfirmsEachUpdate() = runTest {
        live.follow(ref, chat, "base-1")
        assertEquals(
            listOf(jsonObject("""{"type":"watch_chat","watch":1,"workspace_id":"w","chat_id":"c","base":"base-1"}""")),
            sent.toList(),
        )
        assertEquals(jsonObject("""{"text":"Hello"}"""), live.receive(delta(1, 1, """{"o":{"text":{"a":"lo"}}}"""), ref))
        assertEquals(jsonObject("""{"type":"confirm_chat","watch":1,"seq":1}"""), sent.last())
        assertEquals(jsonObject("""{"text":"Hello!"}"""), live.receive(delta(1, 2, """{"o":{"text":{"a":"!"}}}"""), ref))
    }

    @Test
    fun updatesOfAnEarlierWatchAreIgnored() = runTest {
        live.follow(ref, chat, "base-1")
        live.follow(ref, chat, "base-2")
        assertNull(live.receive(delta(1, 1, """{"v":{}}"""), ref))
        assertEquals(2, sent.size)
    }

    @Test
    fun aClosedOrChangedChatStopsTheUpdates() = runTest {
        for (open in listOf(null, ChatRef("w", "other"))) {
            live.follow(ref, chat, "base")
            val watch = sent.last()["watch"].toString().toInt()
            assertNull(live.receive(delta(watch, 1, """{"v":{}}"""), open))
            assertEquals(jsonObject("""{"type":"unwatch_chat"}"""), sent.last())
        }
    }

    @Test
    fun aPatchThatDoesNotFitAsksForTheWholeChat() = runTest {
        live.follow(ref, chat, "base-1")
        assertNull(live.receive(delta(1, 1, """{"a":"x"}"""), ref))
        assertEquals(jsonObject("""{"type":"watch_chat","watch":2,"workspace_id":"w","chat_id":"c"}"""), sent.last())
        assertEquals(chat, live.receive(delta(2, 1, """{"v":$chat}"""), ref))
    }

    @Test
    fun olderComputersAreNotAskedForDifferences() = runTest {
        live.supported = false
        live.follow(ref, chat, "base-1")
        live.stop()
        assertEquals(emptyList(), sent)
    }

    @Test
    fun aLostConnectionNeedsNoGoodbye() = runTest {
        live.follow(ref, chat, "base-1")
        live.disconnected()
        live.stop()
        assertEquals(1, sent.size)
    }
}
