package dev.creso.edit

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.util.Log
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.keepScreenOn
import androidx.core.content.ContextCompat
import dev.creso.edit.platform.Clipboard
import dev.creso.edit.platform.Display
import dev.creso.edit.platform.LocalNetworkAccess
import dev.creso.edit.platform.Sharing

/** Android 17 asks before an app may reach devices in the local network. */
class AndroidLocalNetwork(private val context: Context, private val requests: ActivityRequests) : LocalNetworkAccess {
    override val isGranted: Boolean
        get() = Build.VERSION.SDK_INT < Build.VERSION_CODES.CINNAMON_BUN ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

    override suspend fun request(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.CINNAMON_BUN) return true
        return requests.permission(Manifest.permission.ACCESS_LOCAL_NETWORK)
    }

    override fun openSettings() {
        val page = Uri.fromParts("package", context.packageName, null)
        val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, page)
        context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

class AndroidClipboard(private val context: Context) : Clipboard {
    override val confirmsCopy: Boolean get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU

    override fun copy(text: String): Boolean = handOver("copy") {
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("CresoEdit", text))
    }
}

class AndroidSharing(private val context: Context) : Sharing {
    override fun share(text: String): Boolean = handOver("share") {
        val message = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
        context.startActivity(Intent.createChooser(message, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

/** Gives text to the system, which takes about 1 MB at a time and throws a plain [RuntimeException] for more. */
private fun handOver(what: String, give: () -> Unit): Boolean = try {
    give()
    true
} catch (error: RuntimeException) {
    Log.w("CresoEdit", "The system did not $what the text", error)
    false
}

object AndroidDisplay : Display {
    @Composable
    override fun StayOn() = Spacer(Modifier.keepScreenOn())
}
