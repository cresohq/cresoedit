package dev.creso.edit.api

import io.ktor.client.engine.HttpClientEngineBase
import io.ktor.client.engine.HttpClientEngineConfig
import io.ktor.client.engine.callContext
import io.ktor.client.engine.mergeHeaders
import io.ktor.client.plugins.SocketTimeoutException
import io.ktor.client.plugins.HttpTimeoutCapability
import io.ktor.client.plugins.HttpTimeoutConfig
import io.ktor.client.plugins.websocket.WebSocketCapability
import io.ktor.client.request.ClientUpgradeContent
import io.ktor.client.request.HttpRequestData
import io.ktor.client.request.HttpResponseData
import io.ktor.http.Headers
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpProtocolVersion
import io.ktor.http.HttpStatusCode
import io.ktor.http.cio.ConnectionOptions
import io.ktor.http.cio.HttpHeadersMap
import io.ktor.http.cio.RequestResponseBuilder
import io.ktor.http.cio.Response
import io.ktor.http.cio.parseHttpBody
import io.ktor.http.cio.parseResponse
import io.ktor.http.content.OutgoingContent
import io.ktor.http.fullPath
import io.ktor.http.headers
import io.ktor.http.hostWithPortIfSpecified
import io.ktor.util.date.GMTDate
import io.ktor.utils.io.ByteReadChannel
import io.ktor.utils.io.ByteWriteChannel
import io.ktor.utils.io.InternalAPI
import io.ktor.utils.io.reader
import io.ktor.utils.io.readAvailable
import io.ktor.utils.io.readBuffer
import io.ktor.utils.io.writeFully
import io.ktor.utils.io.writer
import io.ktor.websocket.RawWebSocket
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.job
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.io.EOFException
import kotlinx.io.readByteArray
import kotlin.coroutines.CoroutineContext

/** A connection that carries bytes both ways. Each call can be cancelled. */
interface ByteStream {
    /** Waits for bytes and returns how many came, or [AT_END]. */
    suspend fun read(into: ByteArray): Int

    /** Sends the first [length] bytes. */
    suspend fun write(from: ByteArray, length: Int)

    /** Ends it. Whatever still waits for it fails. */
    fun end()

    companion object {
        const val AT_END = -1
    }
}

/**
 * HTTP/1.1 and WebSockets over the streams that [open] makes, whatever the URL says: the engine of iOS opens its
 * connections itself. Each request has a stream of its own, and its answer is read to the end before anybody gets it.
 * It knows what the app needs: bodies that are there as a whole, and no redirects.
 */
@OptIn(InternalAPI::class)
class StreamEngine(private val open: suspend () -> ByteStream) : HttpClientEngineBase("creso-streams") {
    override val config = HttpClientEngineConfig()

    override val supportedCapabilities = setOf(HttpTimeoutCapability, WebSocketCapability)

    override suspend fun execute(data: HttpRequestData): HttpResponseData {
        val callContext = callContext()
        return withContext(callContext) {
            val started = GMTDate()
            val stream = open()
            var isKept = false
            try {
                stream.send(head(data), data)
                body(data)?.let { stream.send(it, data) }
                // How long it takes to connect is up to the stream. An answer may take its time as long as some of it
                // comes now and then, and a WebSocket may be quiet for ever after its start.
                val asksForWebSocket = data.body is ClientUpgradeContent
                val input = CoroutineScope(callContext).incoming {
                    if (asksForWebSocket) stream.read(it) else data.patiently { stream.read(it) }
                }
                val response = data.patiently { Start(parseResponse(input)) }.response
                    ?: throw EOFException("The connection ended before the answer")
                response.use {
                    val status = HttpStatusCode(it.status, it.statusText.toString())
                    val version = HttpProtocolVersion.parse(it.version)
                    val headers = it.headers.copied()
                    val answer: Any = if (status == HttpStatusCode.SwitchingProtocols) {
                        isKept = true
                        callContext.job.invokeOnCompletion { stream.end() }
                        webSocket(stream, input, callContext)
                    } else {
                        ByteReadChannel(content(it, version, input))
                    }
                    HttpResponseData(status, started, headers, version, answer, callContext)
                }
            } finally {
                if (!isKept) stream.end()
            }
        }
    }

    private fun webSocket(stream: ByteStream, input: ByteReadChannel, context: CoroutineContext) =
        RawWebSocket(input, CoroutineScope(context).outgoing(stream), masking = true, coroutineContext = context)

    private fun CoroutineScope.incoming(read: suspend (ByteArray) -> Int): ByteReadChannel = writer {
        val buffer = ByteArray(CHUNK)
        while (true) {
            val count = read(buffer)
            if (count == ByteStream.AT_END) break
            channel.writeFully(buffer, 0, count)
            channel.flush()
        }
    }.channel

    private fun CoroutineScope.outgoing(stream: ByteStream): ByteWriteChannel = reader {
        val buffer = ByteArray(CHUNK)
        while (true) {
            val count = channel.readAvailable(buffer)
            if (count < 0) break
            if (count > 0) stream.write(buffer, count)
        }
    }.channel

    private suspend fun content(response: Response, version: HttpProtocolVersion, input: ByteReadChannel): ByteArray {
        if (response.status in WITHOUT_BODY) return ByteArray(0)
        val length = response.headers[HttpHeaders.ContentLength]?.toString()?.toLongOrNull() ?: -1
        val encoding = response.headers[HttpHeaders.TransferEncoding]
        val connection = ConnectionOptions.parse(response.headers[HttpHeaders.Connection])
        val content = withContext(this.dispatcher) {
            val parts = writer { parseHttpBody(version, length, encoding, connection, input, channel) }
            parts.channel.readBuffer().readByteArray()
        }
        if (length >= 0 && content.size < length) throw EOFException("The connection ended within the answer")
        return content
    }

    private companion object {
        const val CHUNK = 16 * 1024
        val WITHOUT_BODY = listOf(204, 304)
    }
}

/** The beginning of an answer, or `null` when there is none. */
private class Start(val response: Response?)

/** In parts, so that a long recording may take its time as long as it moves. */
private suspend fun ByteStream.send(bytes: ByteArray, request: HttpRequestData) {
    for (from in bytes.indices step PART) {
        val part = bytes.copyOfRange(from, minOf(from + PART, bytes.size))
        request.patiently { write(part, part.size) }
    }
}

private const val PART = 64 * 1024

/** Gives up when [wait] takes longer than the request may leave the app waiting. */
@OptIn(InternalAPI::class)
private suspend fun <T : Any> HttpRequestData.patiently(wait: suspend () -> T): T {
    val withinMs = getCapabilityOrNull(HttpTimeoutCapability)?.socketTimeoutMillis
    if (withinMs == null || withinMs == HttpTimeoutConfig.INFINITE_TIMEOUT_MS) return wait()
    return withTimeoutOrNull(withinMs) { wait() } ?: throw SocketTimeoutException(this)
}

private fun body(request: HttpRequestData): ByteArray? = when (val body = request.body) {
    is OutgoingContent.ByteArrayContent -> body.bytes()
    is OutgoingContent.NoContent -> null
    else -> error("This connection cannot send ${body::class}")
}

@OptIn(InternalAPI::class)
private fun head(request: HttpRequestData): ByteArray {
    val builder = RequestResponseBuilder()
    try {
        builder.requestLine(request.method, request.url.fullPath, HttpProtocolVersion.HTTP_1_1.toString())
        builder.headerLine(HttpHeaders.Host, request.url.hostWithPortIfSpecified)
        body(request)?.let { builder.headerLine(HttpHeaders.ContentLength, it.size.toString()) }
        var asksForUpgrade = false
        mergeHeaders(request.headers, request.body) { name, value ->
            if (name.equals(HttpHeaders.ContentLength, ignoreCase = true)) return@mergeHeaders
            if (name.equals(HttpHeaders.Upgrade, ignoreCase = true)) asksForUpgrade = true
            builder.headerLine(name, value)
        }
        if (!asksForUpgrade) builder.headerLine(HttpHeaders.Connection, "close")
        builder.emptyLine()
        return builder.build().readByteArray()
    } finally {
        builder.release()
    }
}

/** They live longer than the answer they were read from. */
private fun HttpHeadersMap.copied(): Headers = headers {
    for (at in offsets()) append(nameAtOffset(at).toString(), valueAtOffset(at).toString())
}
