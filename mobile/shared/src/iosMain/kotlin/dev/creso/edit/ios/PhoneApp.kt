package dev.creso.edit.ios

import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.window.ComposeUIViewController
import dev.creso.edit.api.createHttpClient
import dev.creso.edit.platform.Platform
import dev.creso.edit.session.AppController
import dev.creso.edit.session.createApp
import dev.creso.edit.ui.CresoApp
import dev.creso.edit.ui.currentPalette
import platform.UIKit.UIDevice
import platform.UIKit.UIViewController

/** The app as `mobile/iosApp` sees it. Create it once, on the main thread, and keep it. */
class PhoneApp {
    private val screen = TopScreen()
    private val clock = ClockFormat()
    private val controller: AppController = createApp(platform(), createHttpClient(privateEngine()))
    private val inbox = SharedInbox.open()

    private fun platform(): Platform {
        val settings = FileStore.open()
        val secrets = KeychainStore()
        // The Keychain survives deleting the app; tokens without their computers are of no use.
        if (settings.isNew && secrets.clear()) settings.write()
        return Platform(
            deviceName = UIDevice.currentDevice.name,
            updatableVersion = null,
            settings = settings,
            secrets = secrets,
            localNetwork = IosLocalNetwork(),
            networkChanges = networkChanges(),
            images = IosImages(screen),
            scanner = CameraQrScanner(),
            clipboard = IosClipboard(),
            sharing = IosSharing(screen),
            callAudio = IosCallAudio(),
            replyAudio = IosReplyAudio(),
            dictationAudio = IosDictationAudio(),
            display = IosDisplay,
            uses24HourClock = { clock.is24Hour },
            allowsHttpEverywhere = false,
            canCloseKeyboard = false,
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

    /** The app came to the screen or left it. */
    fun visibilityChanged(visible: Boolean) {
        if (visible) clock.refresh()
        controller.visibilityChanged(visible)
    }

    /** Takes over what the share extension left, if there is something. */
    fun receiveShares() {
        inbox?.moveTo(controller.incoming)
    }
}
