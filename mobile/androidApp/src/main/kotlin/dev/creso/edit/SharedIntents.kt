package dev.creso.edit

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.util.Log
import androidx.core.content.IntentCompat
import dev.creso.edit.logic.AttachedImage
import dev.creso.edit.logic.SharedAddress
import dev.creso.edit.session.IncomingShares

/** Takes text and images from the share sheet of Android. Any app can send anything here. */
class SharedIntents(private val context: Context, private val images: AndroidImages) {
    private val ownAuthorities: Set<String> by lazy {
        val providers = context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PROVIDERS).providers
        providers.orEmpty().flatMapTo(mutableSetOf()) { it.authority.orEmpty().split(';') }
    }

    /** Hands over what [intent] shares; does nothing for any other intent, like the one of the launcher. */
    fun receive(intent: Intent, incoming: IncomingShares) {
        if (intent.action != Intent.ACTION_SEND && intent.action != Intent.ACTION_SEND_MULTIPLE) return
        // Opened from the recent apps: the content was already there the first time.
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        val (text, addresses) = try {
            intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty() to addresses(intent)
        } catch (error: RuntimeException) {
            // Android reads the extras only now and throws whatever a broken one causes.
            Log.w(TAG, "The shared content cannot be read: $error")
            "" to emptyList()
        }
        incoming.receive(text, addresses.map { address -> suspend { read(address) } })
    }

    private fun addresses(intent: Intent): List<Uri> {
        if (intent.action == Intent.ACTION_SEND) {
            return listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
        }
        // Before Android 14 nothing checks what is in the list.
        val list: List<*>? = IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
        return list.orEmpty().filterIsInstance<Uri>()
    }

    private suspend fun read(address: Uri): AttachedImage? {
        if (!SharedAddress.isForeign(address.scheme, address.authority, ownAuthorities)) {
            Log.w(TAG, "Refused a shared address that is not a file of another app")
            return null
        }
        return images.readShared(address)
    }

    private companion object {
        const val TAG = "SharedIntents"
    }
}
