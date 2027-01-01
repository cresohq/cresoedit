package dev.creso.edit.session

import dev.creso.edit.api.CompanionApi
import dev.creso.edit.api.ReadAloudReason
import dev.creso.edit.live.ChatRef
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

@OptIn(ExperimentalCoroutinesApi::class)
class ReadingAloudTest {
    private val chat = ChatRef("w1", "c1")
    private val reply = Reply(chat, 2)

    private fun test(block: suspend TestScope.(TestApp, FakeComputer) -> Unit) = runTest {
        val phone = TestApp(this)
        phone.show()
        val desk = phone.paired("desk")
        phone.session.openChat(chat)
        runCurrent()
        block(phone, desk)
    }

    private fun TestScope.tap(phone: TestApp, reply: Reply = this@ReadingAloudTest.reply) {
        phone.app.reading.toggle(phone.session.api, reply)
        runCurrent()
    }

    /** Taps the reply and lets the computer begin with it. */
    private fun TestScope.reads(phone: TestApp, desk: FakeComputer, reply: Reply = this@ReadingAloudTest.reply): FakeReading {
        tap(phone, reply)
        return desk.readings.last().also {
            it.sound(1, 2)
            runCurrent()
        }
    }

    private fun assertSilent(phone: TestApp, desk: FakeComputer) {
        assertNull(phone.app.reading.current)
        assertTrue(phone.replyAudio.sounds.all { it.isClosed }, "the phone is silent")
        assertTrue(desk.readings.all { it.isClosed }, "the computer stops as well")
    }

    @Test
    fun aReplyIsReadToItsLastSound() = test { phone, desk ->
        assertTrue(assertNotNull(phone.session.me).readAloud)
        tap(phone)
        val reading = desk.readings.single()
        assertEquals("/api/v1/workspaces/w1/chats/c1/messages/2/read-aloud?answer=1&from=0", reading.path)
        assertEquals(reply, phone.app.reading.current)
        assertTrue(phone.replyAudio.sounds.isEmpty(), "music goes on until there is something to hear")
        reading.sound(1, 2)
        reading.sound(3, 4)
        reading.end(ReadAloudReason.Done)
        runCurrent()
        val sound = phone.replyAudio.sounds.single()
        assertEquals(listOf<Byte>(1, 2, 3, 4), sound.played)
        assertEquals(reply, phone.app.reading.current, "the last words are still to be heard")
        assertFalse(sound.isClosed)
        sound.isSilent.value = true
        runCurrent()
        assertSilent(phone, desk)
        assertNull(phone.app.reading.state)
        assertTrue(phone.toasts().isEmpty())
    }

    @Test
    fun anotherTapPausesAndResumesFromSavedSentenceAndCanSwitchToFull() = test { phone, desk ->
        phone.app.reading.toggle(phone.session.api, reply, hasEarlierNotes = true)
        runCurrent()
        val first = desk.readings.single()
        first.at(0, listOf(50, 50, 50, 50))
        first.sound(*ByteArray(SENTENCE * 4))
        first.end(ReadAloudReason.Done)
        runCurrent()
        // Played halfway through the 4-sentence passage -> sentence 2.
        phone.replyAudio.sounds.single().playedBytes = SENTENCE * 2L + SENTENCE * 3 / 4
        tap(phone)
        assertSilent(phone, desk)
        val paused = assertNotNull(phone.app.reading.state)
        assertFalse(paused.playing)
        assertEquals(2, paused.sentence)
        assertTrue(paused.onlyAnswer)

        // Tapping again resumes from sentence 2.
        tap(phone)
        val resumed = desk.readings.last()
        assertEquals("/api/v1/workspaces/w1/chats/c1/messages/2/read-aloud?answer=1&from=2", resumed.path)
        resumed.sound(1, 2)
        runCurrent()
        assertEquals(reply, phone.app.reading.current)

        // Switching to full reply drops ?answer=1 and restarts at sentence 0.
        phone.app.reading.setOnlyAnswer(phone.session.api, onlyAnswer = false)
        runCurrent()
        val full = desk.readings.last()
        assertEquals("/api/v1/workspaces/w1/chats/c1/messages/2/read-aloud?from=0", full.path)
        full.sound(1, 2)
        runCurrent()

        // Another reply takes over, and audio interruption pauses the current one.
        val other = Reply(chat, 4)
        reads(phone, desk, other)
        assertEquals(other, phone.app.reading.current)
        phone.replyAudio.sounds[1].interrupt()
        assertEquals(other, phone.app.reading.current)
        phone.replyAudio.sounds.last().interrupt()
        runCurrent()
        assertSilent(phone, desk)
        assertEquals(other, phone.app.reading.state?.reply)
        assertEquals(false, phone.app.reading.state?.playing)
    }

    /** A long reply with the notes before its answer: three sections of four sentences, two seconds each. */
    private fun TestScope.readsSections(phone: TestApp, desk: FakeComputer): FakeReading {
        runCurrent()
        return desk.readings.last().also { reading ->
            val from = reading.path.substringAfter("from=").toInt()
            for (section in from / 4..2) {
                val first = maxOf(from, section * 4)
                reading.at(first, List(section * 4 + 4 - first) { 30 })
                repeat(section * 4 + 4 - first) { reading.sound(*ByteArray(SENTENCE)) }
            }
            runCurrent()
            assertTrue(phone.replyAudio.sounds.last().played.isNotEmpty())
        }
    }

    @Test
    fun aReplyGoesOnWhereItWasHeardAndNotWhereItsSoundEnds() = test { phone, desk ->
        val reading = phone.app.reading
        for (onlyAnswer in listOf(false, true)) {
            val path = "/api/v1/workspaces/w1/chats/c1/messages/2/read-aloud?${if (onlyAnswer) "answer=1&" else ""}from="
            // All three sections are on the phone, and the second one plays.
            reading.read(phone.session.api, reply, onlyAnswer, hasEarlierNotes = true)
            readsSections(phone, desk)
            phone.replyAudio.sounds.last().playedBytes = SENTENCE * 5L + SENTENCE * 9 / 10
            reading.pause()
            runCurrent()
            assertSilent(phone, desk)
            reading.resume(phone.session.api)
            readsSections(phone, desk)
            assertEquals(path + 5, desk.readings.last().path)
            // The second pause counts from where the reading began again.
            phone.replyAudio.sounds.last().playedBytes = SENTENCE * 3L + SENTENCE * 9 / 10
            reading.pause()
            reading.resume(phone.session.api)
            runCurrent()
            assertEquals(path + 8, desk.readings.last().path)
            // Nothing was heard yet.
            reading.pause()
            reading.resume(phone.session.api)
            runCurrent()
            assertEquals(path + 8, desk.readings.last().path)
        }
        assertTrue(phone.toasts().isEmpty())
    }

    @Test
    fun aResumeThatFailsKeepsThePlace() = test { phone, desk ->
        val reading = phone.app.reading
        reading.read(phone.session.api, reply, onlyAnswer = false, hasEarlierNotes = true)
        readsSections(phone, desk)
        phone.replyAudio.sounds.last().playedBytes = SENTENCE * 5L + SENTENCE * 9 / 10
        reading.pause()
        runCurrent()
        fun assertPaused(name: String) {
            runCurrent()
            val state = assertNotNull(reading.state, name)
            assertEquals(Triple(false, false, 5), Triple(state.playing, state.onlyAnswer, state.sentence), name)
        }
        desk.reachable = false
        reading.resume(phone.session.api)
        assertPaused("no answer")
        desk.reachable = true
        reading.resume(phone.session.api)
        runCurrent()
        desk.readings.last().drop()
        assertPaused("the connection broke before the first sound")
        reading.resume(phone.session.api)
        runCurrent()
        desk.readings.last().end(ReadAloudReason.Failed, "In a call.")
        assertPaused("the computer cannot read now")
        assertEquals(listOf(CompanionApi.NO_ANSWER, ReadingAloud.LOST, "In a call."), phone.toasts())
    }

    @Test
    fun aReadingThatBreaksOffGoesOnWhereItWasHeard() = test { phone, desk ->
        val reading = phone.app.reading
        val ways = mapOf<String, (FakeReading) -> Unit>(
            "the connection broke" to { it.drop() },
            "another device took the voice" to { it.end(ReadAloudReason.Stopped) },
        )
        for ((name, breakOff) in ways) {
            reading.read(phone.session.api, reply, onlyAnswer = false, hasEarlierNotes = true)
            val first = readsSections(phone, desk)
            phone.replyAudio.sounds.last().playedBytes = SENTENCE * 5L + SENTENCE * 9 / 10
            breakOff(first)
            runCurrent()
            assertSilent(phone, desk)
            assertEquals(5, reading.state?.sentence, name)
        }
    }

    @Test
    fun anOlderComputerStartsOverAndTheUserLearnsWhy() = test { phone, desk ->
        reads(phone, desk)
        phone.replyAudio.sounds.last().playedBytes = 2L
        tap(phone)
        assertTrue(phone.toasts().isEmpty(), "pausing alone is fine")
        reads(phone, desk)
        assertEquals(listOf(ReadingAloud.STARTS_OVER), phone.toasts())
        assertEquals(reply, phone.app.reading.current)
    }

    @Test
    fun leavingTheAppPausesSoReturningCanContinue() = test { phone, desk ->
        phone.app.reading.toggle(phone.session.api, reply)
        runCurrent()
        val first = desk.readings.single()
        first.at(0, listOf(50, 50))
        first.sound(*ByteArray(SENTENCE * 2))
        first.end(ReadAloudReason.Done)
        runCurrent()
        phone.replyAudio.sounds.single().playedBytes = SENTENCE + SENTENCE * 3L / 4

        phone.app.visibilityChanged(false)
        runCurrent()
        assertSilent(phone, desk)
        assertEquals(false, phone.app.keepsScreenOn)
        val paused = assertNotNull(phone.app.reading.state)
        assertFalse(paused.playing)
        assertEquals(1, paused.sentence)

        phone.app.visibilityChanged(true)
        runCurrent()
        phone.app.reading.resume(phone.session.api)
        runCurrent()
        assertEquals("/api/v1/workspaces/w1/chats/c1/messages/2/read-aloud?answer=1&from=1", desk.readings.last().path)
    }

    @Test
    fun leavingTheChatOrTheAppStopsIt() = test { phone, desk ->
        val ways = mapOf<String, () -> Unit>(
            "back" to { phone.session.closeChat() },
            "another chat" to { phone.session.openChat(ChatRef("w1", "c2")) },
            "another app" to { phone.app.visibilityChanged(false) },
            "a call" to { phone.app.calls.open(assertNotNull(phone.app.selected), phone.session, chat) },
            "another computer" to { phone.app.openDemo() },
        )
        for ((name, leave) in ways) {
            phone.app.visibilityChanged(true)
            phone.session.openChat(chat)
            runCurrent()
            reads(phone, desk)
            assertEquals(reply, phone.app.reading.current, name)
            leave()
            runCurrent()
            assertSilent(phone, desk)
        }
        assertTrue(phone.toasts().isEmpty())
    }

    @Test
    fun theUserLearnsWhyNothingIsRead() = test { phone, desk ->
        tap(phone)
        desk.readings.last().end(ReadAloudReason.Failed, "Download the voice.")
        runCurrent()
        assertSilent(phone, desk)
        reads(phone, desk).drop()
        runCurrent()
        assertSilent(phone, desk)
        desk.reachable = false
        tap(phone)
        assertSilent(phone, desk)
        assertEquals(listOf("Download the voice.", ReadingAloud.LOST, CompanionApi.NO_ANSWER), phone.toasts())
    }

    @Test
    fun anotherPhoneTakesTheVoiceWithoutAMessage() = test { phone, desk ->
        reads(phone, desk).end(ReadAloudReason.Stopped)
        runCurrent()
        assertSilent(phone, desk)
        assertTrue(phone.toasts().isEmpty())
    }

    @Test
    fun theScreenStaysOnWhileSomethingIsReadOrACallRuns() = test { phone, desk ->
        fun assertScreen(staysOn: Boolean, state: String) = assertEquals(staysOn, phone.app.keepsScreenOn, state)
        assertScreen(false, "idle")
        tap(phone)
        assertScreen(true, "preparing")
        val reading = desk.readings.last()
        reading.sound(1, 2)
        runCurrent()
        assertScreen(true, "reading")
        reading.end(ReadAloudReason.Done)
        runCurrent()
        assertScreen(true, "the last words")
        phone.replyAudio.sounds.last().isSilent.value = true
        runCurrent()
        assertScreen(false, "read to the end")

        reads(phone, desk)
        tap(phone)
        assertScreen(false, "stopped")
        reads(phone, desk).end(ReadAloudReason.Failed)
        runCurrent()
        assertScreen(false, "failed")
        reads(phone, desk)
        phone.app.visibilityChanged(false)
        assertScreen(false, "locked")
        phone.app.visibilityChanged(true)
        runCurrent()

        reads(phone, desk)
        phone.app.calls.open(assertNotNull(phone.app.selected), phone.session, chat)
        runCurrent()
        assertNull(phone.app.reading.current)
        assertScreen(true, "a call takes over")
        desk.calls.single().start()
        runCurrent()
        phone.app.calls.hide()
        reads(phone, desk)
        phone.app.reading.stop()
        runCurrent()
        assertScreen(true, "stopped during a call")
        reads(phone, desk)
        assertNotNull(phone.app.calls.current).hangUp()
        runCurrent()
        assertScreen(true, "still reading after the call")
        phone.app.reading.stop()
        runCurrent()
        assertScreen(false, "both ended")
    }

    @Test
    fun theComputerTurnsItOff() = test { phone, desk ->
        desk.emit("""{"type":"host_settings_updated","allow_approvals":true,"planned_messages":true,"read_aloud":false}""")
        runCurrent()
        assertFalse(assertNotNull(phone.session.me).readAloud)
    }

    private companion object {
        /** Two seconds. */
        const val SENTENCE = 96_000
    }
}
