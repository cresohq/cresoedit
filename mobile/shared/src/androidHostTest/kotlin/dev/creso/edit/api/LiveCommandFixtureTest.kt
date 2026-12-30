package dev.creso.edit.api

import dev.creso.edit.live.json
import dev.creso.edit.session.Appearances
import dev.creso.edit.session.ComputerSession
import dev.creso.edit.session.FakeReplyAudio
import dev.creso.edit.session.MemoryStore
import dev.creso.edit.session.ReadingAloud
import dev.creso.edit.session.FakeConnection
import dev.creso.edit.session.HomeTab
import dev.creso.edit.session.SessionEnvironment
import dev.creso.edit.session.SpokenReplies
import dev.creso.edit.session.Toasts
import dev.creso.edit.live.ChatRef
import dev.creso.edit.logic.Times
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonArray
import kotlin.test.Test
import kotlin.test.assertEquals

/** The commands this app sends over the live connection are the ones the computer accepts. */
@OptIn(ExperimentalCoroutinesApi::class)
class LiveCommandFixtureTest {
    @Test
    fun theComputerAcceptsEveryCommandOfThisApp() = runTest {
        val connection = FakeConnection()
        val settings = MemoryStore()
        val reading = ReadingAloud(FakeReplyAudio(), backgroundScope, Toasts(), settings)
        val environment = SessionEnvironment(
            backgroundScope, UnconfinedTestDispatcher(testScheduler), Times(), Toasts(),
            SpokenReplies(reading, Appearances(settings), Times(), { true }, { false }),
            onChatLeft = {}, onMe = {}, onRevoked = {},
        )
        val session = ComputerSession(
            CompanionApi(RecordedTransport(), UnconfinedTestDispatcher(testScheduler)), { connection }, environment,
        )
        val live = ApiFixtures.read("live.json")
        connection.emit(live.field("events").field("resync").toString())
        session.connect()
        runCurrent()
        session.refreshGit()
        for (action in listOf("play", "pause", "stop", "refresh")) session.controlPilot("ws-1", action)
        session.stopPilotIssue("ws-1", 42)
        runCurrent()
        session.selectTab(HomeTab.Pilot)
        runCurrent()
        session.openChat(ChatRef("ws-1", "chat-1"))
        runCurrent()
        connection.emit(live.field("chat").field("deltas").jsonArray.first().toString())
        runCurrent()
        session.closeChat()
        advanceTimeBy(61_000)

        val accepted = ApiFixtures.read("requests.json").field("live").jsonArray.map { it.field("send") }
        assertEquals(accepted.toSet(), connection.sent.map(::json).toSet())
    }
}
