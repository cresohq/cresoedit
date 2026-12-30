package dev.creso.edit

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import dev.creso.edit.logic.NotificationKeys
import dev.creso.edit.logic.read
import dev.creso.edit.platform.Secret
import dev.creso.edit.session.PhoneNotifications
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Gets what the Google Play services deliver, also while the app is closed. Only they may call it. */
class PushReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            "com.google.android.c2dm.intent.REGISTRATION" -> PlayPush.answered(intent)
            "com.google.android.c2dm.intent.RECEIVE" -> {
                val message = intent.getByteArrayExtra("rawData")?.decodeToString() ?: return
                val app = context.applicationContext as CresoApplication
                val pending = goAsync()
                CoroutineScope(Dispatchers.Main).launch {
                    try {
                        show(app, message)
                    } finally {
                        pending.finish()
                    }
                }
            }
        }
    }

    private suspend fun show(app: CresoApplication, message: String) {
        val secret = withContext(Dispatchers.Default) { KeystoreSecretStore(app).get(PhoneNotifications.KEYS) }
        val keys = (secret as? Secret.Known)?.let { NotificationKeys.parse(it.value) }
        // Turned off, and Google does not know yet.
        if (secret == Secret.Gone || keys?.computers?.isEmpty() == true) return
        val read = withContext(Dispatchers.Default) { keys?.read(message) }
        if (read != null && read.isMuted) return
        val target = read?.message?.target(read.computer)
        // The app shows it by itself.
        if (read != null && app.isWatching(read.computer)) return
        app.shownNotifications.show(read, showNames = keys?.showNames == true)
        if (target != null) app.arrived(target)
    }
}
