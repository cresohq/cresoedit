package dev.creso.edit

import android.app.Application
import android.os.Build
import android.provider.Settings
import android.text.format.DateFormat
import dev.creso.edit.platform.Platform
import dev.creso.edit.session.AppController
import dev.creso.edit.session.createApp

/** Holds the app's state, so it outlives the activity. */
class CresoApplication : Application() {
    val requests = ActivityRequests()

    val controller: AppController by lazy { createApp(platform()) }

    private fun platform() = Platform(
        deviceName = deviceName(),
        updatableVersion = updatableVersion(this),
        settings = PreferencesStore(this),
        secrets = KeystoreSecretStore(this),
        localNetwork = AndroidLocalNetwork(this, requests),
        networkChanges = networkChanges(this),
        images = AndroidImages(this, requests),
        scanner = CameraQrScanner(requests),
        clipboard = AndroidClipboard(this),
        sharing = AndroidSharing(this),
        callAudio = AndroidCallAudio(this, requests),
        replyAudio = AndroidReplyAudio(this),
        display = AndroidDisplay,
        uses24HourClock = { DateFormat.is24HourFormat(this) },
    )

    /** The name the user gave the phone, or its model. */
    private fun deviceName(): String =
        Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)?.takeIf { it.isNotBlank() } ?: Build.MODEL
}
