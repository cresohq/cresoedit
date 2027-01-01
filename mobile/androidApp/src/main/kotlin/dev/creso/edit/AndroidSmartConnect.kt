package dev.creso.edit

import android.content.Context
import dev.creso.edit.api.NoAnswerException
import dev.creso.edit.api.createHttpClient
import dev.creso.edit.logic.ConnectionPath
import dev.creso.edit.platform.RenewedAccess
import dev.creso.edit.platform.SmartAccess
import dev.creso.edit.platform.SmartConnect
import dev.creso.edit.platform.SmartPairing
import dev.creso.edit.platform.SmartState
import io.ktor.client.HttpClient
import io.ktor.client.engine.okhttp.OkHttp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.ConnectionPool
import okhttp3.Dns
import okhttp3.OkHttpClient
import org.json.JSONObject
import java.io.IOException
import java.net.InetAddress
import java.net.Proxy
import java.util.concurrent.TimeUnit

/**
 * Smart Connect with the native library. Without a computer that was paired with an invitation, there is no
 * connection and no thread. With one, the connection is there only while something uses it.
 */
internal class AndroidSmartConnect(private val context: Context) : SmartConnect {
    /** A computer that was asked for something since the app started. */
    private class Way(val token: String?, val computer: Long, val client: HttpClient)

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val ways = mutableMapOf<String, Way>()
    override val states = MutableStateFlow(emptyMap<String, SmartState>())
    private val renewals = Channel<RenewedAccess>(Channel.UNLIMITED)
    override val renewed = renewals.receiveAsFlow()

    override fun relayOf(text: String): String? = NativeSmart.relayOf(text)

    override suspend fun pair(
        invitation: String,
        deviceName: String,
        clientId: String?,
    ): SmartPairing = withContext(Dispatchers.IO) {
        val answer = try {
            JSONObject(NativeSmart.pair(invitation, deviceName, clientId.orEmpty()))
        } catch (_: IOException) {
            return@withContext SmartPairing.Problem.NotReachable
        }
        when (answer.optString("problem")) {
            "" -> SmartPairing.Paired(
                SmartConnect.SCHEME + answer.getString("computer"),
                answer.getString("access"),
                hostId = answer.optString("host_id").takeIf { it.isNotEmpty() && !answer.isNull("host_id") },
                connects = answer.optBoolean("connects"),
            )
            "damaged" -> SmartPairing.Problem.Damaged
            "used" -> SmartPairing.Problem.Used
            "too_often" -> SmartPairing.Problem.TooOften
            "not_understood" -> SmartPairing.Problem.NotUnderstood
            else -> SmartPairing.Problem.NotReachable
        }
    }

    override suspend fun signOut(access: String): Boolean = withContext(Dispatchers.IO) {
        try {
            NativeSmart.signOut(access)
        } catch (_: IOException) {
            false
        }
    }

    override fun client(address: String, access: String): HttpClient = synchronized(ways) {
        val asked = SmartAccess.read(access)
        // The rest of an access changes with each connection, but the token only with a new pairing.
        ways[address]?.takeIf { it.token == asked?.token }?.let { return it.client }
        ways.remove(address)?.let(::end)
        val computer = try {
            NativeSmart.open(access)
        } catch (error: IOException) {
            // It cannot be read, so only pairing again helps.
            throw NoAnswerException(NotPairedException(error.message))
        }
        val client = createHttpClient(OkHttp.create { preconfigured = clientTo(computer) })
        states.update { it + (address to SmartState(null, asked?.onlyRelay == true)) }
        scope.launch { follow(address, computer) }
        ways[address] = Way(asked?.token, computer, client)
        client
    }

    private fun clientTo(computer: Long) = OkHttpClient.Builder()
        .socketFactory(SmartSockets(computer))
        // Nothing is looked up, and no proxy is asked: the sockets know where they lead.
        .dns(object : Dns {
            override fun lookup(hostname: String) = listOf(InetAddress.getLoopbackAddress())
        })
        .proxy(Proxy.NO_PROXY)
        // A connection that waits for another request would keep the way open.
        .connectionPool(ConnectionPool(0, 1, TimeUnit.MILLISECONDS))
        .build()

    /** Passes on what changes until the computer is released. */
    private suspend fun follow(address: String, computer: Long) {
        var network: Job? = null
        while (true) {
            val event = JSONObject(NativeSmart.nextEvent(computer) ?: break)
            if (event.has("access")) {
                val access = event.getString("access")
                val onlyRelay = SmartAccess.read(access)?.onlyRelay == true
                change(address, computer) { it.copy(onlyRelay = onlyRelay) }
                if (isCurrent(address, computer)) renewals.send(RenewedAccess(address, access))
                continue
            }
            val path = pathOf(event)
            change(address, computer) { it.copy(path = path) }
            if (path == null) {
                network?.cancel()
                network = null
            } else if (network == null) {
                // A call goes on in another network, also while the app is not on the screen.
                network = scope.launch { networkChanges(context).collect { networkChanged(computer) } }
            }
        }
        network?.cancel()
    }

    private fun networkChanged(computer: Long) = try {
        NativeSmart.networkChanged(computer)
    } catch (_: IOException) {
        // It was released just now.
    }

    private fun isCurrent(address: String, computer: Long) = synchronized(ways) { ways[address]?.computer == computer }

    /** What an earlier pairing still says counts for nothing. */
    private fun change(address: String, computer: Long, change: (SmartState) -> SmartState) {
        synchronized(ways) {
            if (ways[address]?.computer != computer) return
            states.update { all -> all + (address to change(all[address] ?: SmartState(null, false))) }
        }
    }

    private fun pathOf(event: JSONObject): ConnectionPath? = when (event.optString("path")) {
        "lan" -> ConnectionPath.LocalNetwork
        "tailscale" -> ConnectionPath.Tailscale
        "direct" -> ConnectionPath.Direct
        "internet" -> ConnectionPath.Internet
        "relay" -> ConnectionPath.Relay(event.getString("relay"))
        else -> null
    }

    override fun useOnlyRelay(address: String, onlyRelay: Boolean) {
        val computer = synchronized(ways) { ways[address]?.computer } ?: return
        scope.launch {
            try {
                NativeSmart.useOnlyRelay(computer, onlyRelay)
            } catch (_: IOException) {
                // It was released just now.
            }
        }
    }

    override fun forget(address: String) = synchronized(ways) {
        ways.remove(address)?.let(::end)
        states.update { it - address }
    }

    private fun end(way: Way) {
        NativeSmart.release(way.computer)
        way.client.close()
    }

    override suspend fun pathTo(address: String): ConnectionPath = withContext(Dispatchers.IO) {
        val authority = address.substringAfter("://")
        val host = if (authority.startsWith("[")) authority.drop(1).substringBefore(']') else authority.substringBefore(':')
        val path = try {
            NativeSmart.pathTo(host)
        } catch (_: IOException) {
            null
        }
        when (path) {
            "lan" -> ConnectionPath.LocalNetwork
            "tailscale" -> ConnectionPath.Tailscale
            // The address may lead through something else, and a name may mean anything.
            else -> ConnectionPath.EnteredAddress
        }
    }
}
