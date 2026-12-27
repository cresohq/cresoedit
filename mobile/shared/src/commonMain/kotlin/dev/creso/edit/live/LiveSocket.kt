package dev.creso.edit.live

import dev.creso.edit.api.LiveConnection
import dev.creso.edit.api.NoAnswerException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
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
    /** How one attempt to connect ended. */
    private sealed interface Attempt {
        class Opened(val connection: LiveConnection) : Attempt
        data object Failed : Attempt
        data object Revoked : Attempt

        /** Something changed, so a new attempt is worth more than waiting for this one. */
        data object GivenUp : Attempt
    }

    private val retryNow = Channel<Unit>(Channel.CONFLATED)
    private val probeNow = Channel<Unit>(Channel.CONFLATED)
    private var connection: LiveConnection? = null
    private var received = 0L

    /**
     * Tries again at once: gives up an attempt that is still waiting for an answer, and makes an
     * open connection prove that it is alive.
     */
    fun retry() {
        if (connection == null) retryNow.trySend(Unit) else probeNow.trySend(Unit)
    }

    suspend fun send(text: String): Boolean = connection?.send(text) ?: false

    suspend fun run(): LinkEnd {
        var wait = FIRST_WAIT
        retryNow.tryReceive()
        onStatus(LinkStatus.Connecting)
        while (true) {
            when (val attempt = attemptUntilRetry()) {
                is Attempt.Opened -> {
                    wait = FIRST_WAIT
                    onStatus(LinkStatus.Connected)
                    if (serve(attempt.connection) == REVOKED_CLOSE_CODE) return LinkEnd.Revoked
                    onStatus(LinkStatus.Connecting)
                }
                Attempt.Failed -> onStatus(LinkStatus.NotReachable)
                Attempt.Revoked -> return LinkEnd.Revoked
                Attempt.GivenUp -> {
                    wait = FIRST_WAIT
                    onStatus(LinkStatus.Connecting)
                    continue
                }
            }
            if (withTimeoutOrNull(wait) { retryNow.receive() } != null) {
                wait = FIRST_WAIT
                onStatus(LinkStatus.Connecting)
            } else {
                wait = (wait * WAIT_GROWTH).coerceAtMost(LONGEST_WAIT)
            }
        }
    }

    private suspend fun attemptUntilRetry(): Attempt = coroutineScope {
        val attempt = async { attempt() }
        select {
            attempt.onAwait { it }
            retryNow.onReceive {
                attempt.cancelAndJoin()
                // It may have ended just before; an open connection must not get lost.
                try {
                    attempt.await()
                } catch (_: CancellationException) {
                    currentCoroutineContext().ensureActive()
                    Attempt.GivenUp
                }
            }
        }
    }

    private suspend fun attempt(): Attempt {
        connect()?.let { return Attempt.Opened(it) }
        // A failed handshake does not say why: ask whether this device still counts.
        val paired = withTimeoutOrNull(PAIRED_TIMEOUT) { isPaired() }
        return if (paired == false) Attempt.Revoked else Attempt.Failed
    }

    private suspend fun connect(): LiveConnection? = try {
        withTimeoutOrNull(CONNECT_TIMEOUT) { open() }
    } catch (_: NoAnswerException) {
        null
    }

    /** Handles events until the connection ends; returns its close code. */
    private suspend fun serve(opened: LiveConnection): Int? = coroutineScope {
        probeNow.tryReceive()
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
            var seen = received
            val asked = withTimeoutOrNull(QUIET_TIME) { probeNow.receive() } != null
            if (!asked && received != seen) continue
            seen = received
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

        /** A computer that did not answer the handshake is not worth a long wait. */
        private val PAIRED_TIMEOUT: Duration = 4.seconds
        internal val QUIET_TIME = 30.seconds
        internal val PROBE_TIMEOUT = 4000.milliseconds
        private const val PING = """{"type":"ping"}"""
    }
}
