package dev.creso.edit.ios

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import dev.creso.edit.platform.Clipboard
import dev.creso.edit.platform.Display
import dev.creso.edit.platform.LocalNetworkAccess
import dev.creso.edit.platform.Sharing
import kotlinx.cinterop.CPointer
import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.ObjCObjectVar
import kotlinx.cinterop.useContents
import platform.CoreGraphics.CGRect
import platform.CoreGraphics.CGRectMake
import platform.Foundation.NSDateFormatter
import platform.Foundation.NSLocale
import platform.Foundation.NSURL
import platform.Foundation.currentLocale
import platform.UIKit.UIActivityViewController
import platform.UIKit.UIApplication
import platform.UIKit.UIApplicationOpenSettingsURLString
import platform.UIKit.UIPasteboard
import platform.UIKit.UIPopoverPresentationController
import platform.UIKit.UIPopoverPresentationControllerDelegateProtocol
import platform.UIKit.UIView
import platform.UIKit.UIViewController
import platform.UIKit.popoverPresentationController
import platform.darwin.NSObject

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
    override val confirmsCopy: Boolean get() = false

    override fun copy(text: String): Boolean {
        UIPasteboard.generalPasteboard.string = text
        return true
    }
}

class IosSharing(private val screen: TopScreen) : Sharing {
    /** The popover references it only weakly. */
    private val place = MiddleOfTheScreen()

    @OptIn(ExperimentalForeignApi::class)
    override fun share(text: String): Boolean {
        val top = screen.current ?: return false
        // A second tap while the sheet opens.
        if (top is UIActivityViewController) return true
        val sheet = UIActivityViewController(listOf(text), applicationActivities = null)
        // An iPad shows it as a popover, which crashes without a place: the middle of the screen, without an arrow.
        sheet.popoverPresentationController?.let { popover ->
            popover.sourceView = top.view
            popover.sourceRect = top.view.middle()
            popover.permittedArrowDirections = 0u
            popover.delegate = place
        }
        top.presentViewController(sheet, animated = true, completion = null)
        return true
    }
}

@OptIn(ExperimentalForeignApi::class)
private fun UIView.middle() = bounds.useContents { CGRectMake(size.width / 2, size.height / 2, 0.0, 0.0) }

/** Keeps a popover in the middle when the iPad is turned or the window changes its size. */
@OptIn(ExperimentalForeignApi::class)
private class MiddleOfTheScreen : NSObject(), UIPopoverPresentationControllerDelegateProtocol {
    override fun popoverPresentationController(
        popoverPresentationController: UIPopoverPresentationController,
        willRepositionPopoverToRect: CPointer<CGRect>?,
        inView: CPointer<ObjCObjectVar<UIView?>>?,
    ) {
        val middle = popoverPresentationController.sourceView?.middle() ?: return
        willRepositionPopoverToRect?.let(middle::place)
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
