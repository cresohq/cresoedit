package dev.creso.edit.api

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException

/** The connection on which the computer reads one reply aloud. Closing it stops the reading. */
interface ReadAloudConnection {
    /** The next event, or `null` once the connection is closed. */
    suspend fun receive(): ReadAloudEvent?

    fun close()
}

/** Why the reading is over. */
@Serializable
enum class ReadAloudReason {
    @SerialName("done") Done,

    /** Another reply or a Live call took the voice. */
    @SerialName("stopped") Stopped,
    @SerialName("failed") Failed,
}

sealed interface ReadAloudEvent {
    /** 24 kHz mono PCM with 16-bit little-endian samples. */
    class Sound(val pcm: ByteArray) : ReadAloudEvent

    /** Everything was sent, or nothing more will come. [message] tells the user why. */
    @Serializable
    data class Ended(val reason: ReadAloudReason = ReadAloudReason.Failed, val message: String? = null) : ReadAloudEvent

    companion object {
        /** Reads a text frame; `null` for what this app does not know. */
        fun parse(text: String): ReadAloudEvent? = try {
            CresoJson.decodeFromString<Ended>(text)
        } catch (_: SerializationException) {
            null
        }
    }
}
