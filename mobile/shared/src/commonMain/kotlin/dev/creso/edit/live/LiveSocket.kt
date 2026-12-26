package dev.creso.edit.live

import dev.creso.edit.api.LiveConnection
import dev.creso.edit.api.NoAnswerException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

enum class LinkStatus { Connecting, Connected, NotReachable }

/** Why [LiveSocket.run] ended by itself. */
enum class LinkEnd { Revoked }

/**
 * Keeps one live connection open while [run] runs: reconnects with growing waits, notices dead
 * connections, and ends when the computer revoked this device. Cancelling [run] closes the
 * connection; nothing keeps running then.
 */
class LiveSocket(
    private val open: suspend () -> LiveConnection,
    /** Whether the computer still knows this device; `null` when it does not answer. */
    private val isPaired: suspend () -> Boolean?,
    private val onEvent: suspend (String) -> Unit,
    private val onStatus: (LinkStatus) -> Unit,
) {
    private val retryNow = Channel<Unit>(Channel.CONFLATED)
    private var connection: LiveConnection? = null
    private var received = 0L

    /** Tries again at once instead of waiting for the next attempt. */
    fun retry() {
        retryNow.trySend(Unit)
    }

    suspend fun send(text: String): Boolean = connection?.send(text) ?: false

    suspend fun run(): LinkEnd {
        var wait = FIRST_WAIT
        var status = LinkStatus.Connecting
        onStatus(status)
        while (true) {
            val opened = connect()
            if (opened != null) {
                wait = FIRST_WAIT
                onStatus(LinkStatus.Connected)
                if (serve(opened) == REVOKED_CLOSE_CODE) return LinkEnd.Revoked
                status = LinkStatus.Connecting
            } else {
                // A failed handshake does not say why: ask whether this device still counts.
                if (isPaired() == false) return LinkEnd.Revoked
                status = LinkStatus.NotReachable
            }
            onStatus(status)
            if (withTimeoutOrNull(wait) { retryNow.receive() } != null) {
                wait = FIRST_WAIT
                onStatus(LinkStatus.Connecting)
            } else {
                wait = (wait * WAIT_GROWTH).coerceAtMost(LONGEST_WAIT)
            }
        }
    }

    private suspend fun connect(): LiveConnection? = try {
        withTimeoutOrNull(CONNECT_TIMEOUT) { open() }
    } catch (_: NoAnswerException) {
        null
    }

    /** Handles events until the connection ends; returns its close code. */
    private suspend fun serve(opened: LiveConnection): Int? = coroutineScope {
        connection = opened
        val watchdog = launch { closeWhenDead(opened) }
        try {
            while (true) {
                val message = opened.receive() ?: break
                received += 1
                onEvent(message)
            }
            opened.closeCode()
        } finally {
            watchdog.cancel()
            connection = null
            opened.close()
        }
    }

    /**
     * A phone that changed networks may never see its old connection close, so a quiet one has to
     * answer a ping or is closed here.
     */
    private suspend fun closeWhenDead(opened: LiveConnection) {
        while (true) {
            val seen = received
            delay(QUIET_TIME)
            if (received != seen) continue
            opened.send(PING)
            delay(PROBE_TIMEOUT)
            if (received == seen) {
                opened.close()
                return
            }
        }
    }

    companion object {
        /** Close code the computer sends when this device was revoked or logged out. */
        const val REVOKED_CLOSE_CODE = 4401
        internal val FIRST_WAIT = 1.seconds
        internal val LONGEST_WAIT = 10.seconds
        private const val WAIT_GROWTH = 1.6
        private val CONNECT_TIMEOUT: Duration = 10.seconds
        internal val QUIET_TIME = 30.seconds
        internal val PROBE_TIMEOUT = 4000.milliseconds
        private const val PING = """{"type":"ping"}"""
    }
}
