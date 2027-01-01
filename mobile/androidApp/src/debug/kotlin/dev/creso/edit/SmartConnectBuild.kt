package dev.creso.edit

import android.content.Context
import android.util.Log
import dev.creso.edit.platform.SmartConnect

/** `null` when the app was built without the native library (`mobile/smart-connect/build.sh`). */
fun smartConnect(context: Context): SmartConnect? = try {
    System.loadLibrary("creso_smart_android")
    NativeSmart.start(context.applicationContext)
    AndroidSmartConnect(context.applicationContext)
} catch (_: UnsatisfiedLinkError) {
    Log.i("SmartConnect", "This build has no Smart Connect")
    null
}
