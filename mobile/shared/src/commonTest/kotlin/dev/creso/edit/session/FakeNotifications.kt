package dev.creso.edit.session

import dev.creso.edit.logic.NotificationKeys
import dev.creso.edit.logic.NotificationTarget
import dev.creso.edit.platform.Notifications

/** Google or Apple, and the notifications on the screen of the phone. */
internal class FakeNotifications : Notifications {
    override var unavailable: String? = null
    override val system = "android"
    override val keys = MemorySecrets()
    var userAllows = true
    var answers = true

    /** Where the phone is reached; another one after each time it was given up. */
    var address: String? = null
    var registrations = mutableListOf<String>()
    var onScreen = listOf<NotificationTarget>()
    private var addresses = 0

    val stored: NotificationKeys get() = keys.values["notifications"]?.let(NotificationKeys::parse) ?: NotificationKeys()

    override suspend fun isAllowed() = userAllows
    override suspend fun allow() = userAllows
    override fun openSettings() = Unit

    override suspend fun register(serverKey: String): String? {
        if (!answers) return null
        registrations += serverKey
        return address ?: "address-${++addresses}".also { address = it }
    }

    override suspend fun unregister(serverKey: String) {
        address = null
    }

    override fun newKey() = ByteArray(32) { it.toByte() }
    override suspend fun shown() = onScreen
    override fun clear(target: NotificationTarget) {
        onScreen = onScreen.filterNot(target::isAbout)
    }
}
