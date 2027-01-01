package dev.creso.edit.api

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement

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

    /** Where the next sound starts in the reply, so pausing can resume from this sentence. */
    @Serializable
    data class At(val at: Int, val weights: List<Int> = emptyList(), val tempo: Int = SLOWEST_TEMPO) : ReadAloudEvent

    /** Everything was sent, or nothing more will come. [message] tells the user why. */
    @Serializable
    data class Ended(val reason: ReadAloudReason = ReadAloudReason.Failed, val message: String? = null) : ReadAloudEvent

    companion object {
        /** The voice never speaks slower, in percent. */
        const val SLOWEST_TEMPO = 50

        /** Reads a text frame; `null` for what this app does not know. */
        fun parse(text: String): ReadAloudEvent? = try {
            val obj = CresoJson.parseToJsonElement(text) as? JsonObject ?: return null
            when {
                "at" in obj -> CresoJson.decodeFromJsonElement<At>(obj)
                "reason" in obj -> CresoJson.decodeFromJsonElement<Ended>(obj)
                else -> null
            }
        } catch (_: SerializationException) {
            null
        }
    }
}
