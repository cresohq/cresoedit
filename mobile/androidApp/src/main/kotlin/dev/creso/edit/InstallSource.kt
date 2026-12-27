package dev.creso.edit

import android.content.Context
import android.content.pm.ApplicationInfo
import android.os.Build

private const val GOOGLE_PLAY = "com.android.vending"

/** The app's version, unless Google Play or a developer updates it. */
fun updatableVersion(context: Context): String? {
    val isDebugBuild = context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
    if (isDebugBuild || installer(context) == GOOGLE_PLAY) return null
    return context.packageManager.getPackageInfo(context.packageName, 0).versionName
}

/** Package that installed the app; `null` when the system does not know. */
private fun installer(context: Context): String? {
    val packages = context.packageManager
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        return packages.getInstallSourceInfo(context.packageName).installingPackageName
    }
    @Suppress("DEPRECATION")
    return packages.getInstallerPackageName(context.packageName)
}
