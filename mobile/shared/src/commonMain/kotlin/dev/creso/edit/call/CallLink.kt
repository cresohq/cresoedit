package dev.creso.edit.call

import dev.creso.edit.api.CallCommand
import dev.creso.edit.api.CallConnection
import dev.creso.edit.api.CallEvent
import dev.creso.edit.api.CallMessage
import dev.creso.edit.api.NoAnswerException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/** Keeps the connection of a call: comes back after a short loss, and gives up after a long one. */
internal class CallLink(private val open: suspend () -> CallConnection, private val networkChanges: Flow<Unit>) {
    private var connection: CallConnection? = null
    private var outbox = Channel<CallMessage>(Channel.UNLIMITED)
    private val networkChanged = Channel<Unit>(Channel.CONFLATED)
    private var received = 0L
    private var isOver = false

    /** Sends [message] after the ones before it, or drops it without a connection. */
    fun send(message: CallMessage) {
        if (connection != null) outbox.trySend(message)
    }

    /** Ends [run] once the connection closes. */
    fun stop() {
        isOver = true
        connection?.close()
    }

    /** Tells the computer that the call is over, after [run] was cancelled. */
    suspend fun hangUp() {
        val last = connection ?: return
        connection = null
        withTimeoutOrNull(HANG_UP_TIMEOUT) {
            // Closing drops what is not on its way yet. The computer closes the connection once it knows.
            var isOpen = last.send(CallCommand.HangUp)
            while (isOpen) isOpen = last.receive() != null
        }
        last.close()
    }

    /**
     * Runs until [stop], or until the computer cannot be reached any more; then it returns why.
     * [hello] is the first message of every connection.
     */
    suspend fun run(hello: () -> CallCommand, onEvent: (CallEvent) -> Unit, onConnected: (Boolean) -> Unit): String? = coroutineScope {
        val watching = launch { networkChanges.collect { networkChanged.trySend(Unit) } }
        try {
            var patience = FIRST_PATIENCE
            while (!isOver) {
                val opened = withTimeoutOrNull(patience) { openUntilItWorks() }
                    ?: return@coroutineScope if (patience == FIRST_PATIENCE) NO_ANSWER else CONNECTION_LOST
                patience = LOST_PATIENCE
                serve(opened, hello(), onEvent, onConnected)
            }
            null
        } finally {
            watching.cancel()
        }
    }

    private suspend fun openUntilItWorks(): CallConnection {
        while (true) {
            try {
                withTimeoutOrNull(OPEN_TIMEOUT) { open() }?.let { return it }
            } catch (_: NoAnswerException) {
                // Not back yet.
            }
            delay(RETRY)
        }
    }

    private suspend fun serve(opened: CallConnection, hello: CallCommand, onEvent: (CallEvent) -> Unit, onConnected: (Boolean) -> Unit) =
        coroutineScope {
            val messages = Channel<CallMessage>(Channel.UNLIMITED)
            messages.trySend(hello)
            outbox = messages
            connection = opened
            val helpers = launch {
                launch { for (message in messages) if (!opened.send(message)) break }
                launch { closeWhenDead(opened) }
            }
            onConnected(true)
            // When this is cancelled, `hangUp` still needs the connection.
            while (true) {
                val event = opened.receive() ?: break
                received += 1
                onEvent(event)
            }
            helpers.cancel()
            connection = null
            opened.close()
            onConnected(false)
        }

    /** A phone that changed networks may never see its old connection close. */
    private suspend fun closeWhenDead(opened: CallConnection) {
        networkChanged.tryReceive()
        while (true) {
            withTimeoutOrNull(PING_INTERVAL) { networkChanged.receive() }
            val seen = received
            opened.send(CallCommand.Ping)
            delay(PONG_TIMEOUT)
            if (received == seen) {
                opened.close()
                return
            }
        }
    }

    internal companion object {
        val FIRST_PATIENCE: Duration = 10.seconds

        /** The computer keeps a call this long without its phone. */
        val LOST_PATIENCE = 30.seconds
        val OPEN_TIMEOUT = 5.seconds
        val RETRY = 1.seconds
        val PING_INTERVAL = 10.seconds
        val PONG_TIMEOUT = 4.seconds
        val HANG_UP_TIMEOUT = 2.seconds
        const val NO_ANSWER = "The computer does not answer."
        const val CONNECTION_LOST = "The connection to the computer was lost."
    }
}
