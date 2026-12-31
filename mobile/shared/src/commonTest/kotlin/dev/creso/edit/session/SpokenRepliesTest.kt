package dev.creso.edit.session

import dev.creso.edit.api.ApiResponse
import dev.creso.edit.api.ReadAloudReason
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.Chime
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.minutes

private const val PATH = "/api/v1/workspaces/w1/chats/c1/messages"
private const val OLD = """{"id":1,"role":"User","text":"hi"},{"id":2,"role":"Assistant","text":"Hello","answer_start":0}"""

@OptIn(ExperimentalCoroutinesApi::class)
class SpokenRepliesTest {
    private val ref = ChatRef("w1", "c1")

    private inner class Desk(val test: TestScope, val phone: TestApp, val computer: FakeComputer) {
        val chat get() = assertNotNull(phone.session.openChat)

        fun send(text: String, dictated: Boolean = true) {
            if (dictated) chat.composer.insert(text) else chat.composer.type(text)
            ChatActions(phone.session).send(chat) { it() }
            test.runCurrent()
        }

        /** The computer sends the chat with [messages] after the first two. */
        fun state(messages: String, state: String = "working", more: String = "") {
            computer.emit("""{"type":"chat_updated","workspace_id":"w1","chat":${detail(messages, state, more)}}""")
            test.runCurrent()
        }

        /** The user leaves the app and comes back when the chat looks like this. */
        fun returnTo(messages: String, state: String = "working") {
            phone.app.visibilityChanged(false)
            computer.answers["GET /api/v1/workspaces/w1/chats/c1?live=1"] = ApiResponse(200, detail(messages, state))
            phone.show()
        }

        private fun detail(messages: String, state: String, more: String = ""): String {
            val all = listOf(OLD, messages).filter { it.isNotEmpty() }.joinToString(",")
            return """{"live_base":"b","summary":${computer.summary(more = ""","run_state":"$state"""")},"messages":[$all]$more}"""
        }

        val read get() = computer.readings.map { it.path }
        val chimes get() = phone.replyAudio.sounds.count { it.played == Chime.PCM.toList() }
    }

    private fun user(id: Long, text: String) = """{"id":$id,"role":"User","text":"$text"}"""
    private fun answer(id: Long, text: String = "Done", start: Int? = 0) =
        """{"id":$id,"role":"Assistant","text":"$text"${start?.let { ""","answer_start":$it""" }.orEmpty()}}"""
    private fun queue(id: Long, text: String) = ""","queue_items":[{"id":$id,"text":"$text"}]"""

    private fun test(block: suspend TestScope.(Desk) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        val computer = phone.paired("desk")
        phone.session.openChat(ref)
        runCurrent()
        val desk = Desk(this, phone, computer)
        desk.state("", "idle")
        block(desk)
    }

    @Test
    fun theAnswerIsReadOnceItIsFinished() = test { desk ->
        desk.send("fix it")
        desk.state(user(3, "fix it"))
        desk.state("${user(3, "fix it")},${answer(4, "Let me look", start = null)}")
        assertTrue(desk.read.isEmpty())
        desk.state("${user(3, "fix it")},${answer(4, "Let me look. Done", start = 12)}", "idle")
        assertEquals(listOf("$PATH/4/read-aloud?answer=1&from=0"), desk.read)
        assertEquals(Reply(ref, 4), desk.phone.app.reading.current)
        desk.state("${user(3, "fix it")},${answer(4, "Let me look. Done", start = 12)},${user(5, "next")}", "working")
        assertEquals(1, desk.read.size)
        desk.phone.app.reading.stop()
        runCurrent()
        assertTrue(desk.computer.readings.single().isClosed)
    }

    @Test
    fun typedMessagesAndTheSettingKeepItQuiet() = test { desk ->
        desk.send("fix it", dictated = false)
        desk.state("${user(3, "fix it")},${answer(4)}", "idle")
        desk.phone.app.appearance.readReplies(false)
        desk.send("again please")
        desk.state("${user(3, "fix it")},${answer(4)},${user(5, "again please")},${answer(6)}", "idle")
        assertTrue(desk.read.isEmpty())
    }

    @Test
    fun aQueuedMessageIsFollowedThroughItsChange() = test { desk ->
        desk.send("fix it")
        desk.state("", more = queue(9, "fix it"))
        desk.state("", more = queue(9, "fix it now"))
        val before = "${answer(3, "The earlier one")}"
        desk.phone.clock.at += 30.minutes
        desk.state(before, more = queue(9, "fix it now"))
        assertTrue(desk.read.isEmpty(), "that is the answer to something else")
        desk.state("$before,${user(4, "fix it now")}")
        desk.state("$before,${user(4, "fix it now")},${answer(5)}", "idle")
        assertEquals(listOf("$PATH/5/read-aloud?answer=1&from=0"), desk.read)
    }

    @Test
    fun whatFinishedMeanwhileIsNotReadLater() = test { desk ->
        desk.send("fix it")
        desk.state(user(3, "fix it"))
        desk.returnTo("${user(3, "fix it")},${answer(4)}", "idle")
        desk.state("${user(3, "fix it")},${answer(4)}", "idle")
        assertTrue(desk.read.isEmpty())
        // Still running when the user came back.
        desk.send("and that")
        val asked = "${user(3, "fix it")},${answer(4)},${user(5, "and that")}"
        desk.state(asked)
        desk.returnTo(asked)
        desk.state("$asked,${answer(6)}", "idle")
        assertEquals(listOf("$PATH/6/read-aloud?answer=1&from=0"), desk.read)
    }

    @Test
    fun aTurnWithoutAnAnswerIsForgotten() = test { desk ->
        val stopped = """${user(3, "fix it")},${answer(4, "I", start = null)},{"id":5,"role":"System","text":"Stopped"}"""
        desk.send("fix it")
        desk.state(user(3, "fix it"))
        desk.state(stopped, "idle")
        desk.state("$stopped,${user(6, "typed")},${answer(7)}", "idle")
        assertTrue(desk.read.isEmpty())
        assertEquals(0, desk.chimes)
        desk.send("only tools")
        desk.state("$stopped,${user(8, "only tools")},${answer(9, "", start = null)}", "idle")
        assertTrue(desk.read.isEmpty(), "it ended without words")
    }

    @Test
    fun aStoppedTurnDoesNotPassItsPlaceOn() = test { desk ->
        val noted = """${user(3, "fix it")},{"id":4,"role":"System","text":"Stopped"},${user(5, "typed")}"""
        desk.send("fix it")
        desk.state(noted)
        desk.state("$noted,${answer(6)}", "idle")
        assertTrue(desk.read.isEmpty())
    }

    @Test
    fun aShortSoundCallsTheUserToAQuestionOrAnError() = test { desk ->
        val permission = ""","pending_permission":{"request_id":"p1","title":"Run it?","options":[]}"""
        desk.state("", more = permission)
        assertEquals(0, desk.chimes, "nobody waits for a spoken reply")
        desk.send("fix it")
        desk.state(user(3, "fix it"), "waiting_for_approval", permission)
        assertEquals(0, desk.chimes, "the user saw this one before")
        desk.state(user(3, "fix it"), "waiting_for_approval", permission.replace("p1", "p2"))
        desk.phone.replyAudio.sounds.last().isSilent.value = true
        desk.state(user(3, "fix it"), "waiting_for_approval", permission.replace("p1", "p2").replace("Run", "Start"))
        assertEquals(1, desk.chimes)
        assertTrue(desk.phone.replyAudio.sounds.all { it.isClosed })
        desk.state(user(3, "fix it"), "error")
        assertEquals(2, desk.chimes)
        assertTrue(desk.read.isEmpty())
    }

    @Test
    fun nothingSoundsWhileTheUserSpeaks() = test { desk ->
        desk.send("fix it")
        desk.state(user(3, "fix it"))
        desk.phone.app.dictation.start(desk.phone.session, desk.chat)
        runCurrent()
        desk.phone.dictationAudio.sounds.last().hear(5)
        desk.state("${user(3, "fix it")},${answer(4)}", "idle")
        assertTrue(desk.phone.app.dictation.isRecording)
        assertTrue(desk.read.isEmpty())
    }

    @Test
    fun aNewRecordingStopsTheReading() = test { desk ->
        desk.send("fix it")
        desk.state("${user(3, "fix it")},${answer(4)}", "idle")
        desk.computer.readings.single().sound(1, 2)
        runCurrent()
        desk.phone.app.dictation.start(desk.phone.session, desk.chat)
        runCurrent()
        assertNull(desk.phone.app.reading.current)
        assertTrue(desk.phone.replyAudio.sounds.single().isClosed)
        assertTrue(desk.phone.app.dictation.isRecording)
    }

    @Test
    fun whatIsMissingOnTheComputerIsSaidOnce() = test { desk ->
        val off = """{"type":"host_settings_updated","allow_approvals":true,"planned_messages":true,"read_aloud":false}"""
        desk.computer.emit(off)
        desk.send("one")
        desk.state("${user(3, "one")},${answer(4)}", "idle")
        desk.send("two")
        desk.state("${user(3, "one")},${answer(4)},${user(5, "two")},${answer(6)}", "idle")
        assertEquals(listOf(SpokenReplies.TURN_ON), desk.phone.toasts())

        desk.computer.emit(off.replace("\"read_aloud\":false", "\"read_aloud\":true"))
        var messages = "${user(3, "one")},${answer(4)},${user(5, "two")},${answer(6)}"
        for (id in listOf(7L, 9L)) {
            desk.send("say $id")
            messages += ",${user(id, "say $id")},${answer(id + 1)}"
            desk.state(messages, "idle")
            desk.computer.readings.last().end(ReadAloudReason.Failed, "Download the voice.")
            runCurrent()
        }
        assertEquals(2, desk.read.size)
        assertEquals(listOf(SpokenReplies.TURN_ON, "Download the voice."), desk.phone.toasts())
    }

    @Test
    fun aMessageThatDidNotArriveIsForgotten() = test { desk ->
        desk.computer.answers["POST /api/v1/workspaces/w1/chats/c1/prompt"] = ApiResponse(409, """{"error":"No."}""")
        desk.send("fix it")
        assertEquals("fix it", desk.chat.composer.text)
        // Somebody else says the same.
        desk.state("${user(3, "fix it")},${answer(4)}", "idle")
        assertTrue(desk.read.isEmpty())
    }
}
