package dev.creso.edit

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.RemoteException
import android.util.Log
import androidx.core.content.edit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull
import java.util.UUID
import kotlin.time.Duration.Companion.seconds

/**
 * Push messages through the Google Play services of the phone, the way browsers get Web Push. It needs
 * no library, no project at Google, and no account: the public key of our push server names the sender.
 *
 * It asks the way Google's own library does, through a service. The Play services also have a broadcast
 * for it, but newer ones (26.50) do not answer that any more.
 */
class PlayPush(private val context: Context) {
    /**
     * A registration has a name, and only one in the whole world may ever have it: Google also gives out an
     * address for a name that another phone has or that was given up, but nothing sent to it arrives.
     */
    private val names = context.getSharedPreferences("notifications", Context.MODE_PRIVATE)

    val isAvailable: Boolean
        get() = try {
            context.packageManager.getApplicationInfo(SERVICES, 0).enabled
        } catch (_: PackageManager.NameNotFoundException) {
            false
        }

    /**
     * Returns the address of this app on this phone. The same [serverKey] gives the same one as before,
     * until it is given up with [unregister].
     */
    suspend fun register(serverKey: String): String? {
        val name = names.getString(NAME, null)
            ?: UUID.randomUUID().toString().also { new -> names.edit { putString(NAME, new) } }
        return ask(request(serverKey, name))?.getString("registration_id")?.takeIf { it.isNotEmpty() }
    }

    /** Gives the address up. Without a connection, Google keeps it, but nobody has it any more. */
    suspend fun unregister(serverKey: String) {
        val name = names.getString(NAME, null) ?: return
        names.edit { remove(NAME) }
        ask(request(serverKey, name).apply { for (key in listOf("delete", "X-delete")) putString(key, "1") })
    }

    private fun request(serverKey: String, name: String) = Bundle().apply {
        putString("scope", "GCM")
        for (key in listOf("sender", "subscription", "X-subscription")) putString(key, serverKey)
        // `wp:` marks Web Push.
        for (key in listOf("subtype", "X-subtype")) putString(key, "wp:$name")
    }

    /** Returns the answer of the Play services, or null when they refuse or say nothing. */
    private suspend fun ask(request: Bundle): Bundle? {
        val answer = CompletableDeferred<Bundle?>()
        val connection = Connection(request, answer)
        val service = Intent("com.google.android.c2dm.intent.REGISTER").setPackage(SERVICES)
        try {
            if (!context.bindService(service, connection, Context.BIND_AUTO_CREATE)) {
                Log.w(TAG, "The Play services do not offer notifications")
                return null
            }
            return withTimeoutOrNull(ANSWERS_WITHIN) { answer.await() }
        } catch (error: SecurityException) {
            Log.w(TAG, "The Play services do not let the app ask for notifications", error)
            return null
        } finally {
            context.unbindService(connection)
        }
    }

    private inner class Connection(
        private val request: Bundle,
        private val answer: CompletableDeferred<Bundle?>,
    ) : ServiceConnection {
        private val replies = Messenger(
            Handler(Looper.getMainLooper()) { reply ->
                val data = reply.data.getBundle("data")
                data?.getString("error")?.let { Log.w(TAG, "The Play services refused a request for notifications: $it") }
                answer.complete(data?.takeIf { it.getString("error") == null })
                true
            },
        )

        override fun onServiceConnected(name: ComponentName, service: IBinder) {
            val message = Message.obtain(null, REQUEST, 1, 0)
            message.replyTo = replies
            message.data = Bundle().apply {
                putBoolean("oneWay", false)
                putString("pkg", context.packageName)
                putBundle("data", request)
            }
            try {
                Messenger(service).send(message)
            } catch (error: RemoteException) {
                Log.w(TAG, "The Play services ended while the app asked for notifications", error)
                answer.complete(null)
            }
        }

        /** Android starts them again and calls [onServiceConnected]. */
        override fun onServiceDisconnected(name: ComponentName) = Unit

        override fun onNullBinding(name: ComponentName) {
            answer.complete(null)
        }
    }

    private companion object {
        const val TAG = "CresoEdit"
        const val SERVICES = "com.google.android.gms"
        const val NAME = "name"

        /** A request with an answer. */
        const val REQUEST = 1
        val ANSWERS_WITHIN = 20.seconds
    }
}
