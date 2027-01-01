package dev.creso.edit.api

import io.ktor.client.plugins.HttpTimeout
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpStatusCode
import io.ktor.server.application.Application
import io.ktor.server.application.install
import io.ktor.server.cio.CIO
import io.ktor.server.engine.embeddedServer
import io.ktor.server.request.receiveText
import io.ktor.server.request.uri
import io.ktor.server.response.respond
import io.ktor.server.response.respondBytesWriter
import io.ktor.server.response.respondText
import io.ktor.server.routing.get
import io.ktor.server.routing.post
import io.ktor.server.routing.routing
import io.ktor.server.websocket.WebSockets
import io.ktor.server.websocket.webSocket
import io.ktor.utils.io.writeStringUtf8
import io.ktor.websocket.CloseReason
import io.ktor.websocket.Frame
import io.ktor.websocket.close
import io.ktor.websocket.readText
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The HTTP of Smart Connect on the iPhone, against a real server. */
class StreamEngineTest {
    private class SocketStream(private val socket: Socket, private val ended: () -> Unit) : ByteStream {
        override suspend fun read(into: ByteArray) = waiting { socket.getInputStream().read(into) }

        override suspend fun write(from: ByteArray, length: Int) = waiting { socket.getOutputStream().write(from, 0, length) }

        /** Like the native library: whoever gives up ends the stream, which wakes the thread. */
        private suspend fun <T> waiting(block: () -> T): T = suspendCancellableCoroutine { waits ->
            waits.invokeOnCancellation { socket.close() }
            thread(isDaemon = true) { waits.resumeWith(runCatching(block)) }
        }

        override fun end() {
            socket.close()
            ended()
        }
    }

    private fun transport(port: Int, patienceMs: Long? = null, ended: () -> Unit = {}): KtorTransport {
        val client = createHttpClient(StreamEngine { SocketStream(Socket(InetAddress.getLoopbackAddress(), port), ended) })
        val patient = if (patienceMs == null) client else client.config { install(HttpTimeout) { socketTimeoutMillis = patienceMs } }
        return KtorTransport(patient, "http://smart-connect.invalid", "abc")
    }

    private fun served(server: Application.() -> Unit, test: suspend (Int) -> Unit) = runBlocking {
        val running = embeddedServer(CIO, port = 0, host = "127.0.0.1", module = server).start()
        try {
            withTimeout(LONG_ENOUGH_MS) { test(running.engine.resolvedConnectors().first().port) }
        } finally {
            running.stop(0, 0)
        }
    }

    @Test
    fun requestsAndAnswersArriveWhole() = served({
        routing {
            post("/echo") {
                val sent = call.request.headers
                call.respondText("${call.request.uri} ${sent[HttpHeaders.Host]} ${sent[HttpHeaders.Authorization]} ${call.receiveText()}")
            }
            // Without a length, so that it comes in chunks.
            get("/long") { call.respondBytesWriter { repeat(PARTS) { writeStringUtf8("äöü".repeat(PART)) } } }
            get("/nothing") { call.respond(HttpStatusCode.NoContent) }
            get("/refused") { call.respondText("no", status = HttpStatusCode.Forbidden) }
        }
    }) { port ->
        val transport = transport(port)
        val body = buildJsonObject { put("text", JsonPrimitive("Grüße")) }
        val echo = transport.request(ApiRequest("POST", "/echo?a=b%20c", body)).body
        assertEquals("""/echo?a=b%20c smart-connect.invalid Bearer abc {"text":"Grüße"}""", echo)
        assertEquals("äöü".repeat(PART * PARTS), transport.request(ApiRequest("GET", "/long")).body)
        assertEquals(204 to "", transport.request(ApiRequest("GET", "/nothing")).let { it.status to it.body })
        assertEquals(403 to "no", transport.request(ApiRequest("GET", "/refused")).let { it.status to it.body })
    }

    @Test
    fun aWebSocketCarriesMessagesBothWaysUntilTheComputerSaysGoodbye() = served({
        install(WebSockets)
        routing {
            webSocket("/api/v1/ws") {
                send(Frame.Text(call.request.headers[HttpHeaders.Authorization].orEmpty()))
                for (frame in incoming) {
                    val text = (frame as? Frame.Text)?.readText() ?: continue
                    if (text == "bye") close(CloseReason(4001, "")) else send(Frame.Text(text))
                }
            }
        }
    }) { port ->
        val live = transport(port).openLive()
        assertEquals("Bearer abc", live.receive())
        for (text in listOf("hello", "x".repeat(200_000))) {
            assertTrue(live.send(text))
            assertEquals(text, live.receive())
        }
        assertTrue(live.send("bye"))
        assertNull(live.receive())
        assertEquals(4001, live.closeCode())
    }

    @Test
    fun aWebSocketMayBeQuietForLongerThanAnAnswer() = served({
        install(WebSockets)
        routing {
            webSocket("/api/v1/ws") {
                delay(QUIET_MS)
                send(Frame.Text("still there"))
            }
        }
    }) { port ->
        assertEquals("still there", transport(port, patienceMs = QUIET_MS / 4).openLive().receive())
    }

    @Test
    fun closingAWebSocketEndsItsStream() {
        val ended = CountDownLatch(1)
        served({
            install(WebSockets)
            routing { webSocket("/api/v1/ws") { incoming.receiveCatching() } }
        }) { port ->
            transport(port, ended = ended::countDown).openLive().close()
            assertTrue(ended.await(LONG_ENOUGH_MS, TimeUnit.MILLISECONDS))
        }
    }

    /** A server that reads the request and then does what [then] says. */
    private fun answering(then: (Socket) -> Unit, test: suspend (Int) -> Unit) = ServerSocket(0).use { server ->
        thread(isDaemon = true) {
            server.accept().use {
                it.getInputStream().read(ByteArray(10_000))
                then(it)
            }
        }
        runBlocking { withTimeout(LONG_ENOUGH_MS) { test(server.localPort) } }
    }

    @Test
    fun halfAnAnswerIsNone() {
        for (half in listOf("", "HTTP/1.1 200 OK\r\n", "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf")) {
            answering({ it.getOutputStream().write(half.encodeToByteArray()) }) { port ->
                assertFailsWith<NoAnswerException>(half) { transport(port).request(ApiRequest("GET", "/api/v1/projects")) }
            }
        }
    }

    @Test
    fun aComputerThatSaysNothingIsGivenUp() {
        val done = CountDownLatch(1)
        try {
            answering({ done.await() }) { port ->
                val transport = transport(port, patienceMs = 200)
                assertFailsWith<NoAnswerException> { transport.request(ApiRequest("GET", "/api/v1/projects")) }
            }
        } finally {
            done.countDown()
        }
    }

    private companion object {
        const val LONG_ENOUGH_MS = 60_000L
        const val QUIET_MS = 2_000L
        const val PART = 5_000
        const val PARTS = 20
    }
}
