package dev.creso.edit.ios

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import dev.creso.edit.platform.Clipboard
import dev.creso.edit.platform.Display
import dev.creso.edit.platform.LocalNetworkAccess
import platform.Foundation.NSDateFormatter
import platform.Foundation.NSLocale
import platform.Foundation.NSURL
import platform.Foundation.currentLocale
import platform.UIKit.UIApplication
import platform.UIKit.UIApplicationOpenSettingsURLString
import platform.UIKit.UIPasteboard
import platform.UIKit.UIViewController

/** iOS asks by itself at the first connection, and never tells what the user answered. */
class IosLocalNetwork : LocalNetworkAccess {
    override val isGranted: Boolean get() = true
    override val isCertain: Boolean get() = false

    override suspend fun request(): Boolean = true

    override fun openSettings() {
        val page = NSURL.URLWithString(UIApplicationOpenSettingsURLString) ?: return
        UIApplication.sharedApplication.openURL(page, options = emptyMap<Any?, Any>(), completionHandler = null)
    }
}

class IosClipboard : Clipboard {
    override fun copy(text: String) {
        UIPasteboard.generalPasteboard.string = text
    }
}

object IosDisplay : Display {
    @Composable
    override fun StayOn() {
        DisposableEffect(Unit) {
            UIApplication.sharedApplication.idleTimerDisabled = true
            onDispose { UIApplication.sharedApplication.idleTimerDisabled = false }
        }
    }
}

/** Whether times have an AM or PM, which the user can change while the app is in the background. */
class ClockFormat {
    var is24Hour: Boolean = read()
        private set

    fun refresh() {
        is24Hour = read()
    }

    private fun read(): Boolean =
        NSDateFormatter.dateFormatFromTemplate("j", options = 0u, locale = NSLocale.currentLocale)?.contains('a') != true
}

/** Where the photo library and the camera open: above everything the app shows. */
class TopScreen {
    var root: UIViewController? = null

    val current: UIViewController?
        get() = generateSequence(root) { it.presentedViewController }.lastOrNull { !it.isBeingDismissed() }
}
