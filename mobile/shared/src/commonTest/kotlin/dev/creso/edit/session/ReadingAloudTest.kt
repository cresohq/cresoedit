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
        first.sound(*ByteArray(400))
        first.end(ReadAloudReason.Done)
        runCurrent()
        // Played halfway through the 4-sentence passage -> sentence 2.
        phone.replyAudio.sounds.single().playedBytes = 250L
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

    @Test
    fun leavingTheAppPausesSoReturningCanContinue() = test { phone, desk ->
        phone.app.reading.toggle(phone.session.api, reply)
        runCurrent()
        val first = desk.readings.single()
        first.at(0, listOf(50, 50))
        first.sound(*ByteArray(200))
        first.end(ReadAloudReason.Done)
        runCurrent()
        phone.replyAudio.sounds.single().playedBytes = 120L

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
}
