package dev.creso.edit.live

import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.session.FakeConnection
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

@OptIn(ExperimentalCoroutinesApi::class)
class LiveSocketTest {
    private val statuses = mutableListOf<LinkStatus>()
    private val events = mutableListOf<String>()
    private val connections = mutableListOf<FakeConnection>()
    private var reachable = true
    private var silent = false
    private var paired: Boolean? = null
    private var attempts = 0

    private val socket = LiveSocket(
        open = {
            attempts += 1
            if (silent) awaitCancellation()
            if (!reachable) throw NoAnswerException()
            FakeConnection().also(connections::add)
        },
        isPaired = { if (silent) awaitCancellation() else paired },
        onEvent = events::add,
        onStatus = statuses::add,
    )

    @Test
    fun itReconnectsAfterTheConnectionBroke() = runTest {
        val job = launch { socket.run() }
        runCurrent()
        connections[0].emit("a")
        connections[0].drop()
        advanceTimeBy(1_001)
        connections[1].emit("b")
        runCurrent()
        assertEquals(listOf("a", "b"), events)
        assertEquals(
            listOf(LinkStatus.Connecting, LinkStatus.Connected, LinkStatus.Connecting, LinkStatus.Connected),
            statuses,
        )
        job.cancel()
    }

    @Test
    fun theWaitsGrowUpToTenSeconds() = runTest {
        reachable = false
        val job = launch { socket.run() }
        val at = mutableListOf<Long>()
        while (at.size < 9) {
            runCurrent()
            if (attempts > at.size) at.add(currentTime)
            advanceTimeBy(50)
        }
        val waits = at.zipWithNext { a, b -> b - a }
        assertTrue(waits.first() in 950..1_050, "$waits")
        assertTrue(waits.last() in 9_950..10_050, "$waits")
        assertEquals(LinkStatus.NotReachable, statuses.last())
        job.cancel()
    }

    @Test
    fun retryDoesNotWait() = runTest {
        reachable = false
        val job = launch { socket.run() }
        advanceTimeBy(20_000)
        val before = attempts
        reachable = true
        socket.retry()
        runCurrent()
        assertEquals(before + 1, attempts)
        assertEquals(LinkStatus.Connected, statuses.last())
        job.cancel()
    }

    @Test
    fun retryGivesUpAnAttemptWithoutAnswer() = runTest {
        silent = true
        val job = launch { socket.run() }
        advanceTimeBy(2_000)
        assertEquals(1, attempts)
        silent = false
        socket.retry()
        runCurrent()
        assertEquals(2, attempts)
        assertEquals(LinkStatus.Connected, statuses.last())
        assertFalse(connections.single().isClosed)
        job.cancel()
    }

    @Test
    fun silenceIsReportedInTime() = runTest {
        silent = true
        val job = launch { socket.run() }
        advanceTimeBy(14_001)
        assertEquals(LinkStatus.NotReachable, statuses.last())
        job.cancel()
    }

    @Test
    fun retryChecksAnOpenConnection() = runTest {
        val job = launch { socket.run() }
        runCurrent()
        socket.retry()
        runCurrent()
        assertEquals(PING, connections.single().sent.single())
        connections.single().emit("pong")
        advanceTimeBy(LiveSocket.PROBE_TIMEOUT.inWholeMilliseconds + 1)
        assertFalse(connections.single().isClosed, "an answer keeps the connection")

        socket.retry()
        advanceTimeBy(LiveSocket.PROBE_TIMEOUT.inWholeMilliseconds + 1_002)
        assertTrue(connections.first().isClosed)
        assertEquals(2, connections.size)
        assertEquals(LinkStatus.Connected, statuses.last())
        job.cancel()
    }

    @Test
    fun aRevokedDeviceStopsTrying() = runTest {
        val closed = async { socket.run() }
        runCurrent()
        connections.single().drop(LiveSocket.REVOKED_CLOSE_CODE)
        assertEquals(LinkEnd.Revoked, closed.await())

        // A refused handshake does not say why, so the computer is asked.
        reachable = false
        paired = false
        assertEquals(LinkEnd.Revoked, socket.run())
    }

    @Test
    fun aDeadConnectionIsNoticedAndReplaced() = runTest {
        val job = launch { socket.run() }
        runCurrent()
        advanceTimeBy(LiveSocket.QUIET_TIME.inWholeMilliseconds + 1)
        assertEquals(PING, connections[0].sent.single())
        connections[0].emit("""{"type":"pong"}""")
        advanceTimeBy(LiveSocket.QUIET_TIME.inWholeMilliseconds + 1)
        assertFalse(connections[0].isClosed, "an answered ping keeps the connection")
        advanceTimeBy(LiveSocket.QUIET_TIME.inWholeMilliseconds + LiveSocket.PROBE_TIMEOUT.inWholeMilliseconds + 1_100)
        assertTrue(connections[0].isClosed)
        assertEquals(2, connections.size)
        job.cancel()
    }

    @Test
    fun nothingRunsAfterItWasCancelled() = runTest {
        val job = launch { socket.run() }
        runCurrent()
        job.cancel()
        advanceTimeBy(120_000)
        assertTrue(connections.single().isClosed)
        assertEquals(emptyList(), connections.single().sent)
        assertFalse(socket.send("x"))
    }

    private companion object {
        const val PING = """{"type":"ping"}"""
    }
}
