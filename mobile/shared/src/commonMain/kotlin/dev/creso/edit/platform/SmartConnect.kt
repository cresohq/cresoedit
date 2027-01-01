package dev.creso.edit.platform

import dev.creso.edit.api.CresoJson
import dev.creso.edit.logic.ConnectionPath
import io.ktor.client.HttpClient
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException

/**
 * Reaches a computer in another network, without an address. Only the Android app has it
 * (`docs/smart-connect.md`). An access is the secret that such a pairing leaves: it takes the place of the token.
 */
interface SmartConnect {
    /** The name of the relay in an invitation, or `null` when [text] is no invitation. */
    fun relayOf(text: String): String?

    /** Pairs this phone, which calls itself [clientId]. The code is sent only to the computer that made the invitation. */
    suspend fun pair(invitation: String, deviceName: String, clientId: String?): SmartPairing

    /** Ends the pairing of an access and returns whether the computer knows. */
    suspend fun signOut(access: String): Boolean

    /**
     * A client whose connections all lead to the computer at [address], whatever the URL says. Throws a
     * [NoAnswerException][dev.creso.edit.api.NoAnswerException] with [NotPaired] when the access cannot be read.
     */
    fun client(address: String, access: String): HttpClient

    /** For tests: takes only the relay to the computer at [address], or the best way again. */
    fun useOnlyRelay(address: String, onlyRelay: Boolean)

    /** Ends the connection to the computer at [address], which is not paired any more. */
    fun forget(address: String)

    /** The way to an [address] the user entered, while it answers. */
    suspend fun pathTo(address: String): ConnectionPath

    /** By address, for each computer that was asked for something. */
    val states: StateFlow<Map<String, SmartState>>

    /** The computer is reached in another way from now on: this replaces the access that was saved. */
    val renewed: Flow<RenewedAccess>

    companion object {
        /** What the address of such a computer starts with. Its public identity follows. */
        const val SCHEME = "smart://"
    }
}

/** [path] is `null` while there is no connection. */
data class SmartState(val path: ConnectionPath?, val onlyRelay: Boolean)

class RenewedAccess(val address: String, val access: String)

sealed interface SmartPairing {
    /** [hostId] is what the computer calls itself. With [connects], this phone may bring other devices along. */
    class Paired(
        val address: String,
        val access: String,
        val hostId: String? = null,
        val connects: Boolean = false,
    ) : SmartPairing

    enum class Problem : SmartPairing { Damaged, Used, TooOften, NotUnderstood, NotReachable }
}

/** An exception with this says that the computer removed this phone. */
interface NotPaired

/** The parts of an access the app itself needs. */
@Serializable
class SmartAccess(val token: String, @SerialName("only_relay") val onlyRelay: Boolean = false) {
    companion object {
        fun read(access: String): SmartAccess? = try {
            CresoJson.decodeFromString(serializer(), access)
        } catch (_: SerializationException) {
            null
        }
    }
}
