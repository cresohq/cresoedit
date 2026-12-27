package dev.creso.edit.api

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonObject

/** Something the app sends in a call, over `/api/v1/live`. */
sealed interface CallMessage

/** More sound of what the user is saying: 16 kHz mono PCM with 16-bit little-endian samples. */
class CallRecording(val pcm: ByteArray) : CallMessage

/** What the app tells the computer in a call. */
@Serializable
sealed interface CallCommand : CallMessage {
    /**
     * Starts a call, or goes on with [callId] after the connection was lost. A new call continues the saved
     * [conversationId], if there is one.
     */
    @Serializable
    @SerialName("start")
    data class Start(
        val callId: String? = null,
        val provider: String? = null,
        val profileId: String? = null,
        val model: String? = null,
        val voice: String? = null,
        val language: String,
        val conversationId: String? = null,
    ) : CallCommand

    /**
     * [answers] names the request whose question the user heard to its end right before. With [recorded],
     * the [CallRecording]s before it have all of what the user said, and [text] is only a draft.
     */
    @Serializable
    @SerialName("say")
    data class Say(val text: String, val answers: String? = null, val recorded: Boolean = false) : CallCommand

    /** Whether the user is speaking, so CresoEdit does not start to talk meanwhile. Repeated while it goes on. */
    @Serializable
    @SerialName("hearing")
    data class Hearing(val active: Boolean) : CallCommand

    @Serializable
    @SerialName("interrupt")
    data object Interrupt : CallCommand

    /** The phone can neither listen nor play for now, for example during a phone call. */
    @Serializable
    @SerialName("hold")
    data class Hold(val active: Boolean) : CallCommand

    @Serializable
    @SerialName("hang_up")
    data object HangUp : CallCommand

    @Serializable
    @SerialName("ping")
    data object Ping : CallCommand

    fun toJson(): String = CresoJson.encodeToString(serializer(), this)
}

@Serializable
enum class CallState {
    @SerialName("connecting") Connecting,
    @SerialName("listening") Listening,
    @SerialName("working") Working,
    @SerialName("speaking") Speaking,
}

@Serializable
enum class CallSpeaker {
    @SerialName("you") You,
    @SerialName("agent") Agent,
    /** CresoEdit itself, for example with a question about a request. */
    @SerialName("host") Host,
}

/** Where a request may be answered. */
@Serializable
enum class CallAnswer {
    @SerialName("voice") Voice,
    @SerialName("tap") Tap,
    @SerialName("computer") Computer,
}

/** An agent waits for the user. */
@Serializable
data class CallRequest(
    val id: String,
    val workspaceId: String,
    val chatId: String,
    val requestId: String,
    val project: String = "",
    val chat: String = "",
    val plan: Boolean = false,
    val command: Boolean = false,
    val title: String = "",
    val detail: String = "",
    val answer: CallAnswer = CallAnswer.Computer,
    val allowOption: String? = null,
    val rejectOption: String? = null,
)

/** What the computer sends in a call. */
sealed interface CallEvent {
    @Serializable
    data class Started(
        val callId: String,
        val agent: String = "",
        val voice: String = "",
        val voices: List<String> = emptyList(),
        val conversationId: String? = null,
        /** The computer writes down what the user says itself, from a [CallRecording]. */
        val takesSound: Boolean = false,
    ) : CallEvent

    /** [turn] grows whenever the user takes the turn; sound of an earlier one is out of date. */
    @Serializable
    data class State(val turn: Long, val state: CallState = CallState.Working) : CallEvent

    /** A new line of the transcript, or more text of one. */
    @Serializable
    data class Line(val id: Long, val who: CallSpeaker = CallSpeaker.Host, val text: String = "") : CallEvent
    data class Request(val request: CallRequest) : CallEvent

    /** The voice asks about this request now; the sound of the question follows. */
    @Serializable
    data class Asking(val id: String) : CallEvent

    @Serializable
    data class RequestDone(val id: String) : CallEvent

    @Serializable
    data class Failed(val problem: String = "", val message: String = "") : CallEvent
    data object Ended : CallEvent
    data object Pong : CallEvent

    /** 24 kHz mono PCM with 16-bit little-endian samples. */
    class Sound(val turn: Long, val pcm: ByteArray) : CallEvent

    companion object {
        private const val TURN_BYTES = 4

        /** Reads a text frame; `null` for what this app does not know or need. */
        fun parse(text: String): CallEvent? = try {
            val event = CresoJson.parseToJsonElement(text).jsonObject
            when ((event["type"] as? JsonPrimitive)?.contentOrNull) {
                "started" -> read<Started>(event)
                "state" -> read<State>(event)
                "line" -> read<Line>(event)
                "request" -> Request(read<CallRequest>(event))
                "asking" -> read<Asking>(event)
                "request_done" -> read<RequestDone>(event)
                "failed" -> read<Failed>(event)
                "ended" -> Ended
                "pong" -> Pong
                else -> null
            }
        } catch (_: SerializationException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }

        private inline fun <reified T> read(event: JsonObject): T = CresoJson.decodeFromJsonElement(event)

        /** Reads a binary frame: the turn, then its sound. */
        fun sound(bytes: ByteArray): Sound? {
            if (bytes.size < TURN_BYTES) return null
            val turn = (0 until TURN_BYTES).fold(0L) { turn, at -> turn or ((bytes[at].toLong() and 0xFF) shl (8 * at)) }
            return Sound(turn, bytes.copyOfRange(TURN_BYTES, bytes.size))
        }
    }
}

/** A saved conversation. [title] is the first thing the user said in it. */
@Serializable
data class CallConversation(val id: String, val title: String = "", val agent: String = "", val updatedAtSecs: Long = 0)

@Serializable
data class CallConversations(val conversations: List<CallConversation> = emptyList())
