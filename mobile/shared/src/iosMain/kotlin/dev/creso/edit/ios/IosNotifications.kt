package dev.creso.edit.ios

import dev.creso.edit.logic.NotificationMessage
import dev.creso.edit.logic.NotificationTarget
import dev.creso.edit.platform.Notifications
import dev.creso.edit.platform.SecretStore
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.usePinned
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull
import platform.Foundation.NSURL
import platform.Security.SecRandomCopyBytes
import platform.Security.errSecSuccess
import platform.Security.kSecRandomDefault
import platform.UIKit.UIApplication
import platform.UIKit.UIApplicationOpenNotificationSettingsURLString
import platform.UIKit.registerForRemoteNotifications
import platform.UIKit.unregisterForRemoteNotifications
import platform.UserNotifications.UNAuthorizationOptionAlert
import platform.UserNotifications.UNAuthorizationOptionSound
import platform.UserNotifications.UNAuthorizationStatusAuthorized
import platform.UserNotifications.UNNotification
import platform.UserNotifications.UNNotificationCategory
import platform.UserNotifications.UNNotificationCategoryOptionHiddenPreviewsShowSubtitle
import platform.UserNotifications.UNNotificationCategoryOptionHiddenPreviewsShowTitle
import platform.UserNotifications.UNUserNotificationCenter
import kotlin.experimental.ExperimentalNativeApi
import kotlin.time.Duration.Companion.seconds

/**
 * Notifications that Apple delivers. While the app is closed, the extension in
 * `iosApp/Notifications` reads them with [keys] and says in them what they are about.
 */
@OptIn(ExperimentalForeignApi::class)
class IosNotifications(override val keys: SecretStore) : Notifications {
    private val center = UNUserNotificationCenter.currentNotificationCenter()
    private var waiting: CompletableDeferred<String?>? = null

    init {
        // What the lock screen shows while the phone hides previews. The extension chooses one of them.
        center.setNotificationCategories(
            setOf(
                category("news", 0uL),
                category("named", UNNotificationCategoryOptionHiddenPreviewsShowTitle or UNNotificationCategoryOptionHiddenPreviewsShowSubtitle),
            ),
        )
    }

    private fun category(name: String, options: ULong) = UNNotificationCategory.categoryWithIdentifier(
        name, emptyList<Any>(), emptyList<Any>(), hiddenPreviewsBodyPlaceholder = NotificationMessage.NEWS, options = options,
    )

    override val unavailable: String? = null

    /** Apple has a server of its own for apps that Xcode installs. */
    @OptIn(ExperimentalNativeApi::class)
    override val system = if (Platform.isDebugBinary) "iphone_debug" else "iphone"

    override suspend fun isAllowed(): Boolean {
        val answer = CompletableDeferred<Boolean>()
        center.getNotificationSettingsWithCompletionHandler { answer.complete(it?.authorizationStatus == UNAuthorizationStatusAuthorized) }
        return answer.await()
    }

    override suspend fun allow(): Boolean {
        val answer = CompletableDeferred<Boolean>()
        center.requestAuthorizationWithOptions(UNAuthorizationOptionAlert or UNAuthorizationOptionSound) { allowed, _ -> answer.complete(allowed) }
        return answer.await()
    }

    override fun openSettings() {
        val page = NSURL.URLWithString(UIApplicationOpenNotificationSettingsURLString) ?: return
        UIApplication.sharedApplication.openURL(page, emptyMap<Any?, Any>(), null)
    }

    override suspend fun register(serverKey: String): String? {
        val answer = CompletableDeferred<String?>()
        waiting = answer
        UIApplication.sharedApplication.registerForRemoteNotifications()
        val address = withTimeoutOrNull(ANSWERS_WITHIN) { answer.await() }
        if (waiting === answer) waiting = null
        return address
    }

    /** iOS answered [register]; without an [address] it could not. */
    fun registered(address: ByteArray?) {
        waiting?.complete(address?.toHexString())
    }

    override suspend fun unregister(serverKey: String) = UIApplication.sharedApplication.unregisterForRemoteNotifications()

    override fun newKey(): ByteArray {
        val key = ByteArray(32)
        val status = key.usePinned { SecRandomCopyBytes(kSecRandomDefault, key.size.toULong(), it.addressOf(0)) }
        check(status == errSecSuccess) { "The phone has no random numbers" }
        return key
    }

    override suspend fun shown(): List<NotificationTarget> = delivered().mapNotNull(::targetOf)

    override fun clear(target: NotificationTarget) = center.getDeliveredNotificationsWithCompletionHandler { all ->
        val done = all.orEmpty().filterIsInstance<UNNotification>().filter { targetOf(it)?.isAbout(target) == true }
        center.removeDeliveredNotificationsWithIdentifiers(done.map { it.request.identifier })
    }

    private suspend fun delivered(): List<UNNotification> {
        val answer = CompletableDeferred<List<UNNotification>>()
        center.getDeliveredNotificationsWithCompletionHandler { answer.complete(it.orEmpty().filterIsInstance<UNNotification>()) }
        return answer.await()
    }

    companion object {
        private val ANSWERS_WITHIN = 20.seconds

        /** What it is about, as the extension wrote it down; `null` when it could not read the message. */
        fun targetOf(notification: UNNotification): NotificationTarget? {
            val info = notification.request.content.userInfo
            return NotificationTarget(
                info["computer"] as? String ?: return null,
                info["workspace"] as? String ?: return null,
                info["chat"] as? String ?: return null,
                info["approval"] as? Boolean ?: false,
            )
        }
    }
}
