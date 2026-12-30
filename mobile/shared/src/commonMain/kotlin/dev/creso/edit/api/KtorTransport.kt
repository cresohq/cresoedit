package dev.creso.edit.api

import io.ktor.client.HttpClient
import io.ktor.client.HttpClientConfig
import io.ktor.client.engine.HttpClientEngine
import io.ktor.client.plugins.HttpTimeout
import io.ktor.client.plugins.timeout
import io.ktor.client.plugins.websocket.ClientWebSocketSession
import io.ktor.client.plugins.websocket.WebSockets
import io.ktor.client.plugins.websocket.webSocketSession
import io.ktor.client.request.bearerAuth
import io.ktor.client.request.request
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpMethod
import io.ktor.http.contentType
import io.ktor.websocket.Frame
import io.ktor.websocket.readBytes
import io.ktor.websocket.readText
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.cancel
import kotlinx.coroutines.withTimeoutOrNull

/** The HTTP client shared by all computers, with the usual engine of the platform or with [engine]. */
fun createHttpClient(engine: HttpClientEngine? = null): HttpClient =
    if (engine == null) HttpClient { configure() } else HttpClient(engine) { configure() }

private fun HttpClientConfig<*>.configure() {
    expectSuccess = false
    // The token must never follow a redirect to another address.
    followRedirects = false
    install(HttpTimeout) {
        connectTimeoutMillis = CONNECT_TIMEOUT_MS
        socketTimeoutMillis = ANSWER_TIMEOUT_MS
    }
    install(WebSockets)
}

private const val CONNECT_TIMEOUT_MS = 8_000L
private const val ANSWER_TIMEOUT_MS = 30_000L

/** Every computer answers these at once. iOS has no timeout for connecting, so this one also covers it. */
private const val QUICK_ANSWER_TIMEOUT_MS = 10_000L

/** Restoring a long chat, or searching a large archive, may take the computer this long. */
private const val SLOW_ANSWER_TIMEOUT_MS = 100_000L

/** A large Whisper model on a computer without a graphics card takes longer than the recording itself. */
private fun writingTimeout(recording: Pcm?): Long = SLOW_ANSWER_TIMEOUT_MS + (recording?.bytes?.size ?: 0) / PCM_BYTES_PER_MS * 2L
private const val PCM_BYTES_PER_MS = 32

/** Talks to the CresoEdit at [address] (`http://host:port`, without a path). */
class KtorTransport(
    private val client: HttpClient,
    private val address: String,
    private val token: String?,
) : Transport {
    override suspend fun request(request: ApiRequest): ApiResponse = answered {
        val response = client.request(address + request.path) {
            method = HttpMethod.parse(request.method)
            token?.let { bearerAuth(it) }
            when (request.path.substringAfterLast('/')) {
                "restore", "search" -> timeout { socketTimeoutMillis = SLOW_ANSWER_TIMEOUT_MS }
                "dictation" -> timeout { socketTimeoutMillis = writingTimeout(request.recording) }
                "pair", "me" -> timeout { socketTimeoutMillis = QUICK_ANSWER_TIMEOUT_MS }
            }
            request.body?.let {
                contentType(ContentType.Application.Json)
                setBody(it.toString())
            }
            request.recording?.let {
                contentType(ContentType.Application.OctetStream)
                setBody(it.bytes)
            }
        }
        ApiResponse(response.status.value, response.bodyAsText(), response.headers[HttpHeaders.Location])
    }

    override suspend fun openLive(): LiveConnection = answered { KtorLiveConnection(webSocket("/api/v1/ws?chat_deltas=1")) }

    override suspend fun openCall(): CallConnection = answered { KtorCallConnection(webSocket("/api/v1/live")) }

    override suspend fun openReadAloud(path: String): ReadAloudConnection =
        answered { KtorReadAloudConnection(webSocket(path)) }

    private suspend fun webSocket(path: String): ClientWebSocketSession =
        client.webSocketSession(address.replaceFirst("http", "ws") + path) {
            token?.let { bearerAuth(it) }
        }

    /** Turns every connection problem into [NoAnswerException], but keeps cancellation. */
    private suspend fun <T> answered(block: suspend () -> T): T = try {
        block()
    } catch (error: Exception) {
        currentCoroutineContext().ensureActive()
        throw NoAnswerException(error)
    }
}

private suspend fun ClientWebSocketSession.trySend(frame: Frame): Boolean = try {
    send(frame)
    true
} catch (_: Exception) {
    currentCoroutineContext().ensureActive()
    false
}

private class KtorCallConnection(private val session: ClientWebSocketSession) : CallConnection {
    override suspend fun receive(): CallEvent? {
        while (true) {
            val event = when (val frame = session.incoming.receiveCatching().getOrNull() ?: return null) {
                is Frame.Text -> CallEvent.parse(frame.readText())
                is Frame.Binary -> CallEvent.sound(frame.readBytes())
                else -> null
            }
            if (event != null) return event
        }
    }

    override suspend fun send(message: CallMessage): Boolean = when (message) {
        is CallCommand -> session.trySend(Frame.Text(message.toJson()))
        is CallRecording -> session.trySend(Frame.Binary(true, message.pcm))
    }

    override fun close() = session.cancel()
}

private class KtorReadAloudConnection(private val session: ClientWebSocketSession) : ReadAloudConnection {
    override suspend fun receive(): ReadAloudEvent? {
        while (true) {
            val event = when (val frame = session.incoming.receiveCatching().getOrNull() ?: return null) {
                is Frame.Text -> ReadAloudEvent.parse(frame.readText())
                is Frame.Binary -> ReadAloudEvent.Sound(frame.readBytes())
                else -> null
            }
            if (event != null) return event
        }
    }

    override fun close() = session.cancel()
}

private class KtorLiveConnection(private val session: ClientWebSocketSession) : LiveConnection {
    override suspend fun receive(): String? {
        while (true) {
            val frame = session.incoming.receiveCatching().getOrNull() ?: return null
            if (frame is Frame.Text) return frame.readText()
        }
    }

    override suspend fun send(text: String): Boolean = session.trySend(Frame.Text(text))

    override suspend fun closeCode(): Int? = try {
        withTimeoutOrNull(1_000) {
            (session as? io.ktor.websocket.DefaultWebSocketSession)?.closeReason?.await()?.code?.toInt()
        }
    } catch (_: Exception) {
        // Without a goodbye from the computer, this fails with the reason.
        currentCoroutineContext().ensureActive()
        null
    }

    override fun close() = session.cancel()
}
