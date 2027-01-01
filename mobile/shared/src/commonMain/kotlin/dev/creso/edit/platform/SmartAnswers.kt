package dev.creso.edit.platform

import dev.creso.edit.api.CresoJson
import dev.creso.edit.logic.ConnectionPath
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// What the native library of Smart Connect answers, which is the same on every phone (`mobile/smart-connect`).

@Serializable
private class PairingAnswer(
    val problem: String? = null,
    val computer: String = "",
    val access: String = "",
    @SerialName("host_id") val hostId: String? = null,
    val connects: Boolean = false,
)

fun smartPairing(answer: String): SmartPairing {
    val read = CresoJson.decodeFromString(PairingAnswer.serializer(), answer)
    return when (read.problem) {
        null -> SmartPairing.Paired(
            SmartConnect.SCHEME + read.computer,
            read.access,
            hostId = read.hostId?.takeIf { it.isNotEmpty() },
            connects = read.connects,
        )
        "damaged" -> SmartPairing.Problem.Damaged
        "used" -> SmartPairing.Problem.Used
        "too_often" -> SmartPairing.Problem.TooOften
        "not_understood" -> SmartPairing.Problem.NotUnderstood
        else -> SmartPairing.Problem.NotReachable
    }
}

/** A change of a connection: a new [access], or else another [way], which is `null` while there is none. */
@Serializable
class SmartEvent(val access: String? = null, private val path: String? = null, private val relay: String = "") {
    val way: ConnectionPath?
        get() = when (path) {
            "lan" -> ConnectionPath.LocalNetwork
            "tailscale" -> ConnectionPath.Tailscale
            "direct" -> ConnectionPath.Direct
            "internet" -> ConnectionPath.Internet
            "relay" -> ConnectionPath.Relay(relay)
            else -> null
        }

    companion object {
        fun read(event: String): SmartEvent = CresoJson.decodeFromString(serializer(), event)
    }
}

/** The host in an address the user entered. */
fun hostIn(address: String): String {
    val authority = address.substringAfter("://")
    return if (authority.startsWith("[")) authority.drop(1).substringBefore(']') else authority.substringBefore(':')
}

/** What the library says about [hostIn] an entered address. */
fun enteredPath(path: String?): ConnectionPath = when (path) {
    "lan" -> ConnectionPath.LocalNetwork
    "tailscale" -> ConnectionPath.Tailscale
    // The address may lead through something else, and a name may mean anything.
    else -> ConnectionPath.EnteredAddress
}
