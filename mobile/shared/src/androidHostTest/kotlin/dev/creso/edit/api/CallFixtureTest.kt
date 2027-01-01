package dev.creso.edit.api

import dev.creso.edit.live.json
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertNotNull

/** Both sides of a Live call understand each other. */
class CallFixtureTest {
    private val calls = ApiFixtures.read("calls.json")
    private val events = calls.field("received").jsonArray.map { it.toString() to CallEvent.parse(it.toString()) }

    @Test
    fun theComputerReadsEveryCommandOfThisApp() {
        val commands = listOf(
            CallCommand.Start(null, "ws-1", "chat-1", language = "de-DE"),
            CallCommand.Start("call-1", "ws-1", "chat-1", "en-US"),
            CallCommand.Say("What is going on?"),
            CallCommand.Say("Yes", "ws-1/chat-1/1"),
            CallCommand.Say("What is going on?", recorded = true),
            CallCommand.Hearing(true),
            CallCommand.Hearing(false),
            CallCommand.Interrupt,
            CallCommand.StopWork,
            CallCommand.Hold(true),
            CallCommand.Hold(false),
            CallCommand.HangUp,
            CallCommand.Ping,
        )
        assertEquals(calls.field("sent").jsonArray.map { it.field("send") }, commands.map { json(it.toJson()) })
    }

    @Test
    fun thisAppReadsEveryMessageOfTheComputer() {
        for ((text, event) in events) assertNotNull(event, text)
        val read = events.map { it.second }
        assertEquals(CallEvent.Started("call-1", "Codex", true), read.first())
        assertEquals(CallState.entries, read.filterIsInstance<CallEvent.State>().map { it.state })
        assertEquals(listOf(false, false, true, false), read.filterIsInstance<CallEvent.State>().map { it.working })
        assertEquals(CallSpeaker.entries, read.filterIsInstance<CallEvent.Line>().map { it.who })
        val requests = read.filterIsInstance<CallEvent.Request>().map { it.request }
        assertEquals(CallAnswer.entries, requests.map { it.answer })
        val command = CallRequest(
            "ws-1/chat-1/1", "ws-1", "chat-1", "1", "shop", "Fix the cart", plan = false, command = true,
            "Run command", "cargo test", CallAnswer.Voice, "allow", "reject",
        )
        assertEquals(command, requests.first())
        assertEquals(true to null, requests[1].plan to requests[1].allowOption)
        assertEquals(CallEvent.Asking(command.id), read.single { it is CallEvent.Asking })
        assertEquals(CallEvent.RequestDone(command.id), read.single { it is CallEvent.RequestDone })
        val problems = read.filterIsInstance<CallEvent.Failed>().map { it.problem }
        assertEquals(listOf("no_voice_model", "no_voice", "too_slow", "busy", "agent", "chat", "voice"), problems)
    }

    @Test
    fun thisAppReadsHowReadingAloudEnded() {
        val read = calls.field("read_aloud_ended").jsonArray.map { ReadAloudEvent.parse(it.toString()) }
        val ends = listOf(
            ReadAloudEvent.Ended(ReadAloudReason.Done),
            ReadAloudEvent.Ended(ReadAloudReason.Stopped),
            ReadAloudEvent.Ended(ReadAloudReason.Failed, "What is wrong."),
        )
        assertEquals<List<ReadAloudEvent?>>(ends, read)
        val at = ReadAloudEvent.parse(calls.field("read_aloud_at").toString())
        assertEquals(ReadAloudEvent.At(2, listOf(40, 25), 100), at)
        assertEquals(null, ReadAloudEvent.parse("""{"unknown":1}"""))
    }

    @Test
    fun soundKnowsItsTurn() {
        val bytes = calls.field("sound").jsonArray.map { it.jsonPrimitive.int.toByte() }.toByteArray()
        val sound = assertNotNull(CallEvent.sound(bytes))
        assertEquals(258, sound.turn)
        assertContentEquals(byteArrayOf(1, 0, -1, 127), sound.pcm)
        assertEquals(null, CallEvent.sound(byteArrayOf(1, 2)))
    }

    @Test
    fun unknownMessagesAreIgnored() {
        for (text in listOf("""{"type":"wave"}""", "{}", "[]", "hello", """{"type":"state"}""")) assertEquals(null, CallEvent.parse(text), text)
    }
}
