package dev.creso.edit.session

import dev.creso.edit.api.CresoJson
import dev.creso.edit.api.HostTheme
import dev.creso.edit.platform.KeyValueStore
import dev.creso.edit.platform.Secret
import dev.creso.edit.platform.SecretStore
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.builtins.ListSerializer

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
) {
    val name: String get() = customName ?: hostName.ifEmpty { address.substringAfter("://") }

    val isDemo: Boolean get() = address == DEMO_ADDRESS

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

    private fun decode(json: String?): List<Computer>? = try {
        json?.let { CresoJson.decodeFromString(LIST, it) }
    } catch (_: SerializationException) {
        null
    }

    private fun tokenKey(id: String) = "token.$id"

    private companion object {
        const val COMPUTERS = "computers"
        const val LEAVING = "leaving_computers"
        const val SELECTED = "selected_computer"
        val LIST = ListSerializer(Computer.serializer())
    }
}
