package dev.creso.edit.api

import dev.creso.edit.call.CallLink
import dev.creso.edit.live.LiveSocket
import io.ktor.http.ContentType
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import io.ktor.server.application.install
import io.ktor.server.cio.CIO
import io.ktor.server.engine.embeddedServer
import io.ktor.server.request.receiveText
import io.ktor.server.response.respondRedirect
import io.ktor.server.response.respondText
import io.ktor.server.routing.get
import io.ktor.server.routing.post
import io.ktor.server.routing.routing
import io.ktor.server.websocket.WebSockets
import io.ktor.server.websocket.webSocket
import io.ktor.websocket.CloseReason
import io.ktor.websocket.Frame
import io.ktor.websocket.close
import io.ktor.websocket.readText
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.net.InetAddress
import java.net.ServerSocket
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The real HTTP client against a small server on this machine. */
class KtorTransportTest {
    /** What the phone said in every call that is over. */
    private val calls = Channel<List<String>>(Channel.UNLIMITED)
    private val server = embeddedServer(CIO, port = 0, host = "127.0.0.1") {
        install(WebSockets)
        routing {
            post("/api/v1/echo") {
                val sender = call.request.headers[HttpHeaders.Authorization]
                call.respondText("$sender ${call.request.headers[HttpHeaders.ContentType]} ${call.receiveText()}")
            }
            get("/api/v1/error") { call.respondText("{}", ContentType.Application.Json, HttpStatusCode.NotFound) }
            get("/api/v1/moved") { call.respondRedirect("https://elsewhere.example/") }
            webSocket("/api/v1/live") {
                val said = mutableListOf<String>()
                try {
                    for (frame in incoming) {
                        val text = (frame as? Frame.Text)?.readText() ?: continue
                        said += text
                        if ("hang_up" in text) break
                    }
                } finally {
                    calls.trySend(said)
                }
            }
            webSocket("/api/v1/ws") {
                send(Frame.Text("${call.request.headers[HttpHeaders.Authorization]} ${call.request.queryParameters["chat_deltas"]}"))
                send(Frame.Text((incoming.receive() as Frame.Text).readText()))
                close(CloseReason(LiveSocket.REVOKED_CLOSE_CODE.toShort(), "revoked"))
            }
        }
    }.start()
    private val port = runBlocking { server.engine.resolvedConnectors().first().port }
    private val client = createHttpClient()
    private val transport = KtorTransport(client, "http://127.0.0.1:$port", "secret")

    /** A computer that accepts a WebSocket and, once [open] has it, is gone without a goodbye. */
    private suspend fun <T> openToVanishingComputer(open: suspend (KtorTransport) -> T): T = ServerSocket(0, 1, InetAddress.getLoopbackAddress()).use { socket ->
        val isOpen = CountDownLatch(1)
        thread {
            socket.accept().use { phone ->
                val headers = phone.getInputStream().bufferedReader().lineSequence().takeWhile { it.isNotEmpty() }.toList()
                val key = headers.first { it.startsWith("Sec-WebSocket-Key", ignoreCase = true) }.substringAfter(':').trim()
                val accept = MessageDigest.getInstance("SHA-1").digest("${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11".encodeToByteArray())
                val answer = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
                    "Sec-WebSocket-Accept: ${Base64.getEncoder().encodeToString(accept)}\r\n\r\n"
                phone.getOutputStream().write(answer.encodeToByteArray())
                isOpen.await(10, TimeUnit.SECONDS)
            }
        }
        try {
            open(KtorTransport(client, "http://127.0.0.1:${socket.localPort}", "secret"))
        } finally {
            isOpen.countDown()
        }
    }

    @Test
    fun aComputerThatVanishesOnlyEndsTheConnections() = runBlocking {
        val live = openToVanishingComputer { it.openLive() }
        assertNull(live.receive())
        assertNull(live.closeCode())
        assertNull(openToVanishingComputer { it.openCall() }.receive())
    }

    @Test
    fun hangingUpReachesTheComputerBeforeTheConnectionCloses() = runBlocking {
        repeat(20) {
            val link = CallLink(transport::openCall, emptyFlow())
            val isConnected = CompletableDeferred<Unit>()
            val start = CallCommand.Start(null, "ws-1", "chat-1", language = "de-DE")
            val call = launch { link.run({ start }, {}, { if (it) isConnected.complete(Unit) }) }
            isConnected.await()
            call.cancel()
            link.hangUp()
            val said = withTimeout(5_000) { calls.receive() }
            assertTrue("hang_up" in said.lastOrNull().orEmpty(), "the computer only heard $said")
        }
    }

    @AfterTest
    fun stop() {
        client.close()
        server.stop(0, 0)
    }

    @Test
    fun requestsCarryTheTokenAndJson() = runBlocking {
        val body = buildJsonObject { put("text", "ä 👋") }
        val answer = transport.request(ApiRequest("POST", "/api/v1/echo", body))
        assertEquals(ApiResponse(200, """Bearer secret application/json {"text":"ä 👋"}"""), answer)
    }

    @Test
    fun aRecordingIsSentAsItIs() = runBlocking {
        val answer = transport.request(ApiRequest("POST", "/api/v1/echo", recording = Pcm("\u0001abc".encodeToByteArray())))
        assertEquals(ApiResponse(200, "Bearer secret application/octet-stream \u0001abc"), answer)
    }

    @Test
    fun errorsAndRedirectsAreAnswers() = runBlocking {
        assertEquals(404, transport.request(ApiRequest("GET", "/api/v1/error")).status)
        val moved = transport.request(ApiRequest("GET", "/api/v1/moved"))
        assertEquals(302 to "https://elsewhere.example/", moved.status to moved.location)
    }

    @Test
    fun aClosedPortIsNoAnswer() {
        val nobody = KtorTransport(client, "http://127.0.0.1:1", null)
        runBlocking {
            assertFailsWith<NoAnswerException> { nobody.request(ApiRequest("GET", "/api/v1/me")) }
            assertFailsWith<NoAnswerException> { nobody.openLive() }
        }
    }

    @Test
    fun aRefusedHandshakeIsNoAnswer() {
        val wrong = KtorTransport(client, "http://127.0.0.1:$port/nothing", null)
        runBlocking { assertFailsWith<NoAnswerException> { wrong.openLive() } }
    }

    @Test
    fun theLiveConnectionTalksAndTellsWhyItEnded() = runBlocking {
        val live = transport.openLive()
        assertEquals("Bearer secret 1", live.receive())
        assertTrue(live.send("hello"))
        assertEquals("hello", live.receive())
        assertNull(live.receive())
        assertEquals(LiveSocket.REVOKED_CLOSE_CODE, live.closeCode())
        live.close()
    }
}
