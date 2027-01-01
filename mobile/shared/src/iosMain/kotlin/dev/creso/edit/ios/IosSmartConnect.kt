package dev.creso.edit.ios

import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.api.StreamEngine
import dev.creso.edit.api.createHttpClient
import dev.creso.edit.logic.ConnectionPath
import dev.creso.edit.platform.RenewedAccess
import dev.creso.edit.platform.SmartAccess
import dev.creso.edit.platform.SmartConnect
import dev.creso.edit.platform.SmartEvent
import dev.creso.edit.platform.SmartPairing
import dev.creso.edit.platform.SmartState
import dev.creso.edit.platform.enteredPath
import dev.creso.edit.platform.hostIn
import dev.creso.edit.platform.smartPairing
import io.ktor.client.HttpClient
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.IO
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.io.IOException
import platform.Foundation.NSRecursiveLock

/**
 * Smart Connect with the native library. Without a computer that was paired with an invitation, there is no
 * connection and no thread. With one, the connection is there only while something uses it.
 */
internal class IosSmartConnect : SmartConnect {
    /** A computer that was asked for something since the app started. */
    private class Way(val token: String?, val computer: Long, val client: HttpClient)

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = NSRecursiveLock()
    private val ways = mutableMapOf<String, Way>()
    override val states = MutableStateFlow(emptyMap<String, SmartState>())
    private val renewals = Channel<RenewedAccess>(Channel.UNLIMITED)
    override val renewed = renewals.receiveAsFlow()

    private inline fun <T> locked(block: () -> T): T {
        lock.lock()
        try {
            return block()
        } finally {
            lock.unlock()
        }
    }

    override fun relayOf(text: String): String? = orNull { NativeSmart.relayOf(text) }

    override suspend fun pair(invitation: String, deviceName: String, clientId: String?): SmartPairing =
        withContext(Dispatchers.IO) {
            orNull { smartPairing(NativeSmart.pair(invitation, deviceName, clientId.orEmpty())) }
                ?: SmartPairing.Problem.NotReachable
        }

    override suspend fun signOut(access: String): Boolean = withContext(Dispatchers.IO) {
        orNull { NativeSmart.signOut(access) } ?: false
    }

    override fun client(address: String, access: String): HttpClient = locked {
        val asked = SmartAccess.read(access)
        // The rest of an access changes with each connection, but the token only with a new pairing.
        ways[address]?.takeIf { it.token == asked?.token }?.let { return it.client }
        ways.remove(address)?.let(::end)
        // When it cannot be read, only pairing again helps.
        val computer = orNull { NativeSmart.open(access) } ?: throw NoAnswerException(NotPairedException())
        val client = createHttpClient(StreamEngine { NativeSmart.stream(computer) })
        states.update { it + (address to SmartState(null, asked?.onlyRelay == true)) }
        scope.launch { follow(address, computer) }
        ways[address] = Way(asked?.token, computer, client)
        client
    }

    /** Passes on what changes until the computer is released. */
    private suspend fun follow(address: String, computer: Long) {
        var network: Job? = null
        while (true) {
            val event = SmartEvent.read(NativeSmart.nextEvent(computer) ?: break)
            val access = event.access
            if (access != null) {
                val onlyRelay = SmartAccess.read(access)?.onlyRelay == true
                change(address, computer) { it.copy(onlyRelay = onlyRelay) }
                if (locked { ways[address]?.computer == computer }) renewals.send(RenewedAccess(address, access))
                continue
            }
            val path = event.way
            change(address, computer) { it.copy(path = path) }
            if (path == null) {
                network?.cancel()
                network = null
            } else if (network == null) {
                // A call goes on in another network, also while the app is not on the screen.
                network = scope.launch { networkChanges().collect { orNull { NativeSmart.networkChanged(computer) } } }
            }
        }
        network?.cancel()
    }

    /** What an earlier pairing still says counts for nothing. */
    private fun change(address: String, computer: Long, change: (SmartState) -> SmartState): Unit = locked {
        if (ways[address]?.computer != computer) return
        states.update { all -> all + (address to change(all[address] ?: SmartState(null, false))) }
    }

    override fun useOnlyRelay(address: String, onlyRelay: Boolean) {
        val computer = locked { ways[address]?.computer } ?: return
        scope.launch { orNull { NativeSmart.useOnlyRelay(computer, onlyRelay) } }
    }

    /**
     * The app comes back to the screen. iOS held it in the meantime and closed what it had open, so a connection that
     * nobody uses only looks as if it were there. The one of a call went on.
     */
    fun cameBack() {
        // Not in the background: what the app asks next must already find a new connection.
        for (way in locked { ways.values.toList() }) {
            orNull { NativeSmart.closeUnused(way.computer) }
            // One that is still in use looks for its way again.
            scope.launch { orNull { NativeSmart.networkChanged(way.computer) } }
        }
    }

    override fun forget(address: String) = locked {
        ways.remove(address)?.let(::end)
        states.update { it - address }
    }

    private fun end(way: Way) {
        orNull { NativeSmart.release(way.computer) }
        way.client.close()
    }

    override suspend fun pathTo(address: String): ConnectionPath = withContext(Dispatchers.IO) {
        enteredPath(orNull { NativeSmart.pathTo(hostIn(address)) })
    }

    /** `null` when it did not work, for example because the computer was released just now. */
    private inline fun <T> orNull(call: () -> T): T? = try {
        call()
    } catch (_: IOException) {
        null
    }
}
