package dev.creso.edit

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.util.Log
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration.Companion.seconds

/**
 * Push messages through the Google Play services of the phone, the way browsers get Web Push. It needs
 * no library, no project at Google, and no account: the public key of our push server names the sender.
 */
class PlayPush(private val context: Context) {
    val isAvailable: Boolean
        get() = try {
            context.packageManager.getApplicationInfo(SERVICES, 0).enabled
        } catch (_: PackageManager.NameNotFoundException) {
            false
        }

    /** Returns the address of this app on this phone. The same [serverKey] gives the same one as before. */
    suspend fun register(serverKey: String): String? {
        val answer = CompletableDeferred<String?>()
        waiting = answer
        context.sendBroadcast(request(serverKey, REGISTRATION))
        val address = withTimeoutOrNull(ANSWERS_WITHIN) { answer.await() }
        if (waiting === answer) waiting = null
        return address
    }

    /** Gives the address up, without waiting for the answer. */
    fun unregister(serverKey: String) =
        context.sendBroadcast(request(serverKey, DELETION).putExtra("delete", "1").putExtra("X-delete", "1"))

    private fun request(serverKey: String, name: String) = Intent("com.google.iid.TOKEN_REQUEST").setPackage(SERVICES)
        // Tells the Play services which app asks. It opens nothing.
        .putExtra("app", PendingIntent.getBroadcast(context, 0, Intent().setPackage(context.packageName), PendingIntent.FLAG_IMMUTABLE))
        .putExtra("scope", "GCM")
        .putExtra("sender", serverKey)
        .putExtra("subscription", serverKey)
        .putExtra("X-subscription", serverKey)
        .putExtra("subtype", SUBTYPE)
        .putExtra("X-subtype", SUBTYPE)
        .putExtra("kid", name)

    companion object {
        private const val SERVICES = "com.google.android.gms"

        /** `wp:` marks Web Push. */
        private const val SUBTYPE = "wp:cresoedit"

        /** The answer has it in front of the address. */
        private const val REGISTRATION = "0:cresoedit"
        private const val DELETION = "1:cresoedit"
        private val ANSWERS_WITHIN = 20.seconds

        @Volatile
        private var waiting: CompletableDeferred<String?>? = null

        /** The Play services answered; [PushReceiver] gets it. */
        fun answered(intent: Intent) {
            val answer = intent.getStringExtra("registration_id")
            val error = intent.getStringExtra("error")
            when {
                answer?.startsWith("$REGISTRATION:") == true -> waiting?.complete(answer.removePrefix("$REGISTRATION:"))
                error != null && !error.startsWith(DELETION) -> {
                    Log.w("CresoEdit", "No address for notifications: $error")
                    waiting?.complete(null)
                }
            }
        }
    }
}
