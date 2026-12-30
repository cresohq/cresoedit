package dev.creso.edit.ios

import dev.creso.edit.call.CallStatus
import platform.Foundation.NSDate

/**
 * Shows a running call on the lock screen and in the Dynamic Island. `iosApp` implements it, because only Swift
 * can use ActivityKit. Used on the main thread.
 */
interface CallDisplay {
    /** A call begins. [onHangUp] ends it from the display. */
    fun start(onHangUp: () -> Unit)

    /** [since] is when the computer took the call, `null` before that. */
    fun show(status: CallStatus, since: NSDate?)

    /** The call is over, and nothing of it stays behind. */
    fun end()
}
