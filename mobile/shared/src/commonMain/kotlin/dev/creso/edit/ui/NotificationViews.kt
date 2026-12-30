package dev.creso.edit.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import dev.creso.edit.api.Me
import dev.creso.edit.logic.NotificationKinds
import dev.creso.edit.session.AppController
import dev.creso.edit.session.Computer
import dev.creso.edit.session.PhoneNotifications

/** The settings for notifications from [computer]. Nothing for a computer that sends none. */
@Composable
fun NotificationSettings(app: AppController, computer: Computer, me: Me?) {
    val notifications = app.notifications
    val choice = notifications.choice(computer.id)
    if (computer.isDemo || computer.revoked) return
    // Without a connection, what is on can still be turned off.
    if (if (me == null) !choice.on else me.notifications == null) return
    Heading("Notifications")
    notifications.unavailable?.let {
        Muted(it)
        return
    }
    val isOn = choice.on || notifications.turningOn == computer.id
    SwitchRow("Notifications from ${computer.name}", "Tells you when an agent needs you while the app is closed.", isOn) { on ->
        if (on) notifications.turnOn(computer.id) else notifications.turnOff(computer.id)
    }
    // Looked at again when the user comes back from the system settings.
    val isBlocked by produceState(false, app.isForeground, choice.on) { value = notifications.isBlocked(computer.id) }
    val problem = notifications.problem?.takeIf { it.computer == computer.id }
    problem?.let { Muted(it.text) }
    if (isBlocked && problem == null) Muted(PhoneNotifications.blocked(app.platform.device))
    if (isBlocked || problem?.isBlocked == true) {
        QuietAction("Open the ${app.platform.device.title}'s Settings", notifications::openSettings, Modifier.fillMaxWidth())
    }
    if (!choice.on) return
    val kinds = choice.kinds
    fun set(next: NotificationKinds) {
        notifications.setKinds(computer.id, next)
    }
    SwitchRow("Approvals and Plans", "An agent waits for your answer.", kinds.approvals) { set(kinds.copy(approvals = it)) }
    SwitchRow("Errors", "An agent stopped with an error.", kinds.errors) { set(kinds.copy(errors = it)) }
    SwitchRow("Agent Finished", "An agent is done with its work.", kinds.finished) { set(kinds.copy(finished = it)) }
    SwitchRow("Creso Pilot", "An issue is finished, or no provider is available.", kinds.pilot) { set(kinds.copy(pilot = it)) }
    SwitchRow(
        "Show Chat Names on the Lock Screen",
        "For all computers. When off, the lock screen only shows that CresoEdit has news.",
        notifications.showNames,
    ) { notifications.showNames(it) }
}

/** Makes room for what a tapped notification is about, and opens it. */
@Composable
internal fun OpenTapped(app: AppController, navigator: Navigator) {
    val target = app.tapped
    LaunchedEffect(target) {
        if (target == null) return@LaunchedEffect
        val open = {
            navigator.close()
            navigator.gallery = null
            navigator.pairing = null
            app.calls.hide()
            app.open(target)
        }
        val form = app.session?.routineForm
        if (form == null) {
            open()
        } else {
            // The user may keep what they changed; the notification is still there then.
            app.tapped = null
            leaveRoutineForm(form, navigator, open)
        }
    }
}
