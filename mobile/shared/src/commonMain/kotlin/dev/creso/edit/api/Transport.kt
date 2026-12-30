package dev.creso.edit.api

import kotlinx.serialization.json.JsonElement

/** One request below the computer's address, for example `GET /api/v1/me`, with a [body] or a [recording]. */
data class ApiRequest(val method: String, val path: String, val body: JsonElement? = null, val recording: Pcm? = null)

/** Sound of the microphone: 16 kHz mono, 16-bit little-endian. It never shows up in a log. */
class Pcm(val bytes: ByteArray) {
    override fun equals(other: Any?): Boolean = other is Pcm && bytes.contentEquals(other.bytes)

    override fun hashCode(): Int = bytes.contentHashCode()

    override fun toString(): String = "Pcm(${bytes.size} bytes)"
}

data class ApiResponse(val status: Int, val body: String, val location: String? = null)

/** The computer gave no answer: asleep, off, another network, or the connection broke. */
class NoAnswerException(cause: Throwable? = null) : Exception("No answer", cause)

/** An open live connection. */
interface LiveConnection {
    /** The next event, or `null` once the connection is closed. */
    suspend fun receive(): String?

    /** Sends one command; `false` when the connection is gone. */
    suspend fun send(text: String): Boolean

    /** Close code, known after [receive] returned `null`. */
    suspend fun closeCode(): Int?

    fun close()
}

/** The connection of a Live call. */
interface CallConnection {
    /** The next event that means something to this app, or `null` once the connection is closed. */
    suspend fun receive(): CallEvent?

    /** Sends [message]; `false` when the connection is gone. */
    suspend fun send(message: CallMessage): Boolean

    fun close()
}

/** The way to one computer: over the network, or into the demo. */
interface Transport {
    /** @throws NoAnswerException without an HTTP answer. */
    suspend fun request(request: ApiRequest): ApiResponse

    /** @throws NoAnswerException when the connection cannot be opened, whatever the reason. */
    suspend fun openLive(): LiveConnection

    /** Opens the connection of a Live call. @throws NoAnswerException like [openLive]. */
    suspend fun openCall(): CallConnection = throw NoAnswerException()

    /** Opens the connection at [path] that reads a reply aloud. @throws NoAnswerException like [openLive]. */
    suspend fun openReadAloud(path: String): ReadAloudConnection = throw NoAnswerException()
}
