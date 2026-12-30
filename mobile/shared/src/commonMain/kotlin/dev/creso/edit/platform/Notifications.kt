package dev.creso.edit.platform

import dev.creso.edit.logic.NotificationTarget

/**
 * Notifications that arrive while the app is closed. Google or Apple delivers them; the part of the
 * app that shows them reads them with [keys].
 */
interface Notifications {
    /** Why this phone cannot get any, or `null` when it can. */
    val unavailable: String?

    /** How the computer has to send to this phone: `android`, `iphone`, or `iphone_debug`. */
    val system: String

    /** Secrets that can also be read while the app is closed. Used like every [SecretStore]. */
    val keys: SecretStore

    /** Whether the user lets the app show notifications. */
    suspend fun isAllowed(): Boolean

    /** Asks the user if the system still allows to ask; returns whether it is allowed. */
    suspend fun allow(): Boolean

    /** Opens the notifications of the app in the system settings. */
    fun openSettings()

    /**
     * Registers with Google or Apple and returns where to send notifications for this phone, or
     * `null` without an answer. Only Google needs the public [serverKey].
     */
    suspend fun register(serverKey: String): String?

    /**
     * Ends what [register] with the same key began: nothing arrives any more, and the next [register]
     * gives a new address. Google hands out the old one until then, even when it is of no use any more.
     */
    suspend fun unregister(serverKey: String)

    /** 32 random bytes that nobody can guess. */
    fun newKey(): ByteArray

    /** The notifications the phone shows now. */
    suspend fun shown(): List<NotificationTarget>

    /** Takes the notifications about [target] away. */
    fun clear(target: NotificationTarget)
}
