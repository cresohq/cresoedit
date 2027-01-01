package dev.creso.edit.session

import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.HostTheme
import dev.creso.edit.platform.KeyValueStore
import dev.creso.edit.platform.Secret
import dev.creso.edit.platform.SecretStore
import dev.creso.edit.platform.SmartConnect
import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

/** A paired computer. Its access token is stored apart, in the [SecretStore]. */
@Serializable
data class Computer(
    val id: String,
    val address: String,
    /** Name the computer reports. */
    val hostName: String = "",
    /** Name given in the app, shown instead of [hostName]. */
    val customName: String? = null,
    /** The computer no longer accepts this device; it has to be paired again. */
    val revoked: Boolean = false,
    /** The desktop's last known theme, so the app opens in the right colors. */
    val theme: HostTheme? = null,
    /** What the computer calls itself for good; `null` until one that knows it was asked. */
    val hostId: String? = null,
    /** Whether this phone may connect other devices with it. */
    val connects: Boolean = false,
) {
    val name: String get() = customName ?: hostName.ifEmpty { if (isSmart) "Computer" else address.substringAfter("://") }

    val isDemo: Boolean get() = address == DEMO_ADDRESS

    /** It was paired with an invitation of Smart Connect and has no address a person could type. */
    val isSmart: Boolean get() = address.startsWith(SmartConnect.SCHEME)

    companion object {
        /** The demo is a computer inside the app. */
        const val DEMO_ADDRESS = "demo://creso"
    }
}

/** How a computer can be reached right now, `Unknown` until it was asked. */
enum class ComputerStatus { Unknown, Connecting, Connected, NotReachable, Revoked }

/** Stores the paired computers and their tokens. */
class ComputerStore(private val settings: KeyValueStore, private val secrets: SecretStore) {
    fun load(): List<Computer> = decode(settings.get(COMPUTERS)) ?: emptyList()

    fun save(computers: List<Computer>) {
        settings.set(COMPUTERS, CresoJson.encodeToString(LIST, computers))
    }

    fun token(id: String): Secret = secrets.get(tokenKey(id))

    fun saveToken(id: String, token: String?): Boolean = secrets.set(tokenKey(id), token)

    var selected: String?
        get() = settings.get(SELECTED)
        set(value) = settings.set(SELECTED, value)

    /** Computers that were removed here and could not be told yet. Their tokens are kept until then. */
    var leaving: List<Computer>
        get() = decode(settings.get(LEAVING)) ?: emptyList()
        set(value) = settings.set(LEAVING, value.takeIf { it.isNotEmpty() }?.let { CresoJson.encodeToString(LIST, it) })

    /** Computers that have yet to hear of each other. */
    var introductions: List<Introduction>
        get() = decode(INTRODUCTION_LIST, settings.get(INTRODUCTIONS)) ?: emptyList()
        set(value) =
            settings.set(INTRODUCTIONS, value.takeIf { it.isNotEmpty() }?.let { CresoJson.encodeToString(INTRODUCTION_LIST, it) })

    /** Host IDs of the computers that were removed here: they do not come back by themselves. */
    var removed: List<String>
        get() = decode(ID_LIST, settings.get(REMOVED)) ?: emptyList()
        set(value) = settings.set(REMOVED, value.takeIf { it.isNotEmpty() }?.let { CresoJson.encodeToString(ID_LIST, it) })

    /**
     * The name of this installation for computers, created with the first pairing. It is a secret
     * only so that no backup brings it to another device. `null` when it cannot be read or stored.
     */
    fun clientId(create: () -> String): String? = when (val known = secrets.get(CLIENT_ID)) {
        is Secret.Known -> known.value
        is Secret.Unreadable -> null
        is Secret.Gone -> create().takeIf { secrets.set(CLIENT_ID, it) }
    }

    private fun decode(json: String?): List<Computer>? = decode(LIST, json)

    private fun <T> decode(list: KSerializer<List<T>>, json: String?): List<T>? = try {
        json?.let { CresoJson.decodeFromString(list, it) }
    } catch (_: SerializationException) {
        null
    }

    private fun tokenKey(id: String) = "token.$id"

    private companion object {
        const val COMPUTERS = "computers"
        const val LEAVING = "leaving_computers"
        const val SELECTED = "selected_computer"
        const val INTRODUCTIONS = "introductions"
        const val REMOVED = "removed_computers"
        const val CLIENT_ID = "client"
        val LIST = ListSerializer(Computer.serializer())
        val INTRODUCTION_LIST = ListSerializer(Introduction.serializer())
        val ID_LIST = ListSerializer(String.serializer())
    }
}
