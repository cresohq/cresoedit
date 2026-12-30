package dev.creso.edit

import android.Manifest
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import dev.creso.edit.logic.NotificationKeys
import dev.creso.edit.logic.NotificationTarget
import dev.creso.edit.platform.Notifications
import dev.creso.edit.platform.Secret
import dev.creso.edit.platform.SecretStore
import dev.creso.edit.session.PhoneNotifications
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.security.SecureRandom

class AndroidNotifications(
    private val context: Context,
    private val requests: ActivityRequests,
    private val onScreen: ShownNotifications,
    override val keys: SecretStore,
) : Notifications {
    private val push = PlayPush(context)

    override val unavailable: String?
        get() = if (push.isAvailable) null else "Notifications need the Google Play services, which this phone does not have."
    override val system = "android"

    override suspend fun isAllowed(): Boolean = onScreen.areAllowed(showNames())

    override suspend fun allow(): Boolean {
        val showNames = showNames()
        onScreen.createChannel(showNames)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) requests.permission(Manifest.permission.POST_NOTIFICATIONS)
        return onScreen.areAllowed(showNames)
    }

    private suspend fun showNames(): Boolean = withContext(Dispatchers.Default) {
        (keys.get(PhoneNotifications.KEYS) as? Secret.Known)?.let { NotificationKeys.parse(it.value) }?.showNames == true
    }

    override fun openSettings() {
        val page = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
        context.startActivity(page.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    override suspend fun register(serverKey: String): String? = push.register(serverKey)
    override fun unregister(serverKey: String) = push.unregister(serverKey)
    override fun newKey(): ByteArray = ByteArray(32).also(SecureRandom()::nextBytes)
    override suspend fun shown(): List<NotificationTarget> = onScreen.all()
    override fun clear(target: NotificationTarget) = onScreen.clear(target)
}
