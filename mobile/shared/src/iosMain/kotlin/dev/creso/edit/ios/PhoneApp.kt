package dev.creso.edit.ios

import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.window.ComposeUIViewController
import dev.creso.edit.api.createHttpClient
import dev.creso.edit.platform.DeviceKind
import dev.creso.edit.platform.Platform
import dev.creso.edit.session.AppController
import dev.creso.edit.session.PhoneNotifications
import dev.creso.edit.session.createApp
import dev.creso.edit.ui.CresoApp
import dev.creso.edit.ui.currentPalette
import platform.Foundation.NSBundle
import platform.Foundation.NSData
import platform.UIKit.UIDevice
import platform.UIKit.UIUserInterfaceIdiomPad
import platform.UIKit.UIViewController
import platform.UserNotifications.UNNotification

internal fun currentDevice(): DeviceKind =
    if (UIDevice.currentDevice.userInterfaceIdiom == UIUserInterfaceIdiomPad) DeviceKind.IPad else DeviceKind.IPhone

/**
 * The app as `mobile/iosApp` sees it. Create it once, on the main thread, and keep it. Without a [callDisplay], a
 * call only shows in the app.
 */
class PhoneApp(private val callDisplay: CallDisplay?) {
    private val screen = TopScreen()
    private val clock = ClockFormat()
    private val notifications = IosNotifications(KeychainStore("dev.creso.edit.notifications", appGroup()))
    private val enter = IosEnterKey()
    private val smart = IosSmartConnect()
    private val controller: AppController = createApp(platform(), createHttpClient(privateEngine()))
    private val inbox = SharedInbox.open()

    private fun platform(): Platform {
        val settings = FileStore.open()
        val secrets = KeychainStore()
        // The Keychain survives deleting the app; tokens without their computers are of no use.
        if (settings.isNew && secrets.clear()) {
            notifications.keys.set(PhoneNotifications.KEYS, null)
            settings.write()
        }
        return Platform(
            deviceName = UIDevice.currentDevice.name,
            device = currentDevice(),
            updatableVersion = null,
            settings = settings,
            secrets = secrets,
            localNetwork = IosLocalNetwork(),
            networkChanges = networkChanges(),
            images = IosImages(screen),
            scanner = CameraQrScanner(),
            clipboard = IosClipboard(),
            sharing = IosSharing(screen),
            callAudio = IosCallAudio(callDisplay),
            replyAudio = IosReplyAudio(),
            dictationAudio = IosDictationAudio(),
            display = IosDisplay,
            notifications = notifications,
            enterKey = enter.takeIf { currentDevice() == DeviceKind.IPad },
            uses24HourClock = { clock.is24Hour },
            allowsHttpEverywhere = false,
            canCloseKeyboard = false,
            smartConnect = smart,
        )
    }

    /** The screens of the app. [onDark] tells whether they are dark now, for the status bar. */
    fun viewController(onDark: (Boolean) -> Unit): UIViewController {
        val created = ComposeUIViewController {
            val dark = currentPalette(controller).dark
            LaunchedEffect(dark) { onDark(dark) }
            CresoApp(controller)
        }
        screen.root = created
        return created
    }

    /** iOS says where notifications for this phone go, or that it does not know ([address] is `null`). */
    fun registered(address: NSData?) = notifications.registered(address?.toByteArray())

    /** Whether a notification that arrives while the app is on the screen is shown; the app shows some by itself. */
    fun shouldShow(notification: UNNotification): Boolean {
        val target = IosNotifications.targetOf(notification) ?: return true
        if (controller.isWatching(target.computer)) return false
        controller.notifications.arrived(target)
        return true
    }

    /** The user tapped a notification. */
    fun tapped(notification: UNNotification) {
        IosNotifications.targetOf(notification)?.let { controller.tapped = it }
    }

    /** Whether Enter on a real keyboard is [pressEnter] now instead of a new line. */
    val takesEnter: Boolean get() = enter.isTaken

    fun pressEnter() = enter.press()

    /** The app came to the screen or left it. */
    fun visibilityChanged(visible: Boolean) {
        if (visible) {
            clock.refresh()
            smart.cameBack()
        }
        controller.visibilityChanged(visible)
    }

    /** Shows the running call. The user tapped it outside of the app. */
    fun returnToCall() = controller.calls.returnTo()

    /** Takes over what the share extension left, if there is something. */
    fun receiveShares() {
        inbox?.moveTo(controller.incoming)
    }
}

/** What the app shares with its extension; `Config.xcconfig` has the name. */
private fun appGroup(): String = NSBundle.mainBundle.objectForInfoDictionaryKey("CresoAppGroup") as? String ?: ""
