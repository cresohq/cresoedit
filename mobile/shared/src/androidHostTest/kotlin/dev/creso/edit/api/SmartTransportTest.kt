package dev.creso.edit.api

import dev.creso.edit.logic.ConnectionPath
import dev.creso.edit.platform.NotPaired
import dev.creso.edit.platform.RenewedAccess
import dev.creso.edit.platform.SmartConnect
import dev.creso.edit.platform.SmartPairing
import dev.creso.edit.platform.SmartState
import io.ktor.client.HttpClient
import io.ktor.client.engine.okhttp.OkHttp
import io.ktor.http.HttpHeaders
import io.ktor.server.cio.CIO
import io.ktor.server.engine.embeddedServer
import io.ktor.server.request.host
import io.ktor.server.response.respondText
import io.ktor.server.routing.get
import io.ktor.server.routing.routing
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.runBlocking
import okhttp3.Dns
import okhttp3.OkHttpClient
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketAddress
import javax.net.SocketFactory
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith

/** The HTTP client of Smart Connect, whose sockets lead somewhere else than the URL. */
class SmartTransportTest {
    private class Removed : IOException("removed"), NotPaired

    /** Every socket connects as [connects] says. */
    private class Sockets(private val connects: (Socket) -> Unit) : SocketFactory() {
        override fun createSocket(): Socket = object : Socket() {
            override fun connect(endpoint: SocketAddress?, timeout: Int) = connects(this)
            fun really(port: Int) = super.connect(InetSocketAddress("127.0.0.1", port), 0)
            override fun connect(endpoint: SocketAddress?) = really((endpoint as InetSocketAddress).port)
        }

        override fun createSocket(host: String?, port: Int): Socket = throw IOException()
        override fun createSocket(host: String?, port: Int, local: InetAddress?, localPort: Int): Socket = throw IOException()
        override fun createSocket(host: InetAddress?, port: Int): Socket = throw IOException()
        override fun createSocket(host: InetAddress?, port: Int, local: InetAddress?, localPort: Int): Socket = throw IOException()
    }

    private fun transport(connects: (Socket) -> Unit): SmartTransport {
        val client = OkHttpClient.Builder().socketFactory(Sockets(connects)).dns(object : Dns {
            override fun lookup(hostname: String) = listOf(InetAddress.getLoopbackAddress())
        }).build()
        val smart = object : SmartConnect {
            override fun relayOf(text: String): String? = null
            override suspend fun pair(invitation: String, deviceName: String, clientId: String?) = SmartPairing.Problem.Damaged
            override suspend fun signOut(access: String) = false
            override fun client(address: String, access: String): HttpClient = createHttpClient(OkHttp.create { preconfigured = client })
            override fun useOnlyRelay(address: String, onlyRelay: Boolean) = Unit
            override fun forget(address: String) = Unit
            override suspend fun pathTo(address: String) = ConnectionPath.EnteredAddress
            override val states = MutableStateFlow(emptyMap<String, SmartState>())
            override val renewed = emptyFlow<RenewedAccess>()
        }
        return SmartTransport(smart, "smart://d1", """{"token":"abc","secret":"s3cret"}""")
    }

    @Test
    fun onlyTheTokenOfAnAccessIsSent() = runBlocking {
        val server = embeddedServer(CIO, port = 0, host = "127.0.0.1") {
            routing {
                get("/api/v1/me") { call.respondText("${call.request.headers[HttpHeaders.Authorization]} ${call.request.host()}") }
            }
        }.start()
        try {
            val port = server.engine.resolvedConnectors().first().port
            val transport = transport { it.connect(InetSocketAddress("127.0.0.1", port)) }
            assertEquals("Bearer abc smart-connect.invalid", transport.request(ApiRequest("GET", "/api/v1/me")).body)
        } finally {
            server.stop(0, 0)
        }
    }

    @Test
    fun aComputerThatRemovedThePhoneIsNotJustOutOfReach() = runBlocking<Unit> {
        assertEquals(401, transport { throw Removed() }.request(ApiRequest("GET", "/api/v1/me")).status)
        assertFailsWith<NoAnswerException> { transport { throw IOException("no answer") }.request(ApiRequest("GET", "/api/v1/me")) }
    }
}
