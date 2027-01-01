package dev.creso.edit

import android.app.Application
import android.content.Intent
import android.os.Build
import android.provider.Settings
import android.text.format.DateFormat
import dev.creso.edit.logic.NotificationTarget
import dev.creso.edit.platform.DeviceKind
import dev.creso.edit.platform.Platform
import dev.creso.edit.platform.SecretStore
import dev.creso.edit.session.AppController
import dev.creso.edit.session.createApp

/** Holds the app's state, so it outlives the activity. */
class CresoApplication : Application() {
    val requests = ActivityRequests()

    private val images = AndroidImages(this, requests)
    private val sharedIntents = SharedIntents(this, images)

    private val app = lazy { createApp(platform()) }
    val controller: AppController by app

    val shownNotifications by lazy { ShownNotifications(this) }

    /** Whether the app itself shows what happens on this computer. It may run only for a notification. */
    fun isWatching(computer: String): Boolean = app.isInitialized() && controller.isWatching(computer)

    /** The phone shows a notification about [target] now. */
    fun arrived(target: NotificationTarget) {
        if (app.isInitialized()) controller.notifications.arrived(target)
    }

    /** Called with every intent that opens the window, but not again when the window is only restored. */
    fun receive(intent: Intent) {
        ShownNotifications.targetOf(intent)?.let { controller.tapped = it }
        sharedIntents.receive(intent, controller.incoming)
    }

    private fun platform(secrets: SecretStore = KeystoreSecretStore(this)) = Platform(
        deviceName = deviceName(),
        device = DeviceKind.Android,
        updatableVersion = updatableVersion(this),
        settings = PreferencesStore(this),
        secrets = secrets,
        localNetwork = AndroidLocalNetwork(this, requests),
        networkChanges = networkChanges(this),
        images = images,
        scanner = CameraQrScanner(requests),
        clipboard = AndroidClipboard(this),
        sharing = AndroidSharing(this),
        callAudio = AndroidCallAudio(this, requests),
        replyAudio = AndroidReplyAudio(this),
        dictationAudio = AndroidDictationAudio(this, requests),
        display = AndroidDisplay,
        notifications = AndroidNotifications(this, requests, shownNotifications, secrets),
        uses24HourClock = { DateFormat.is24HourFormat(this) },
        smartConnect = smartConnect(this),
    )

    /** The name the user gave the phone, or its model. */
    private fun deviceName(): String =
        Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)?.takeIf { it.isNotBlank() } ?: Build.MODEL
}
