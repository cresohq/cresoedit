package dev.creso.edit

import android.annotation.SuppressLint
import android.app.KeyguardManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import android.service.notification.StatusBarNotification
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import dev.creso.edit.logic.NotificationMessage
import dev.creso.edit.logic.NotificationTarget
import dev.creso.edit.logic.ReadNotification

/** The notifications from computers that the phone shows. */
class ShownNotifications(private val context: Context) {
    private val manager = NotificationManagerCompat.from(context)

    /** Whether the user lets the app show them. */
    val areAllowed: Boolean
        get() = manager.areNotificationsEnabled() &&
            manager.getNotificationChannel(CHANNEL)?.importance != NotificationManager.IMPORTANCE_NONE

    /** Shows [read], or only that there is news when it could not be read. */
    @SuppressLint("MissingPermission") // Checked in the first line.
    fun show(read: ReadNotification?, showNames: Boolean) {
        if (!manager.areNotificationsEnabled()) return
        createChannel()
        val message = read?.message
        if (message == null) {
            manager.notify(UNREADABLE, ID, news(null, UNREADABLE).build())
            return
        }
        val target = message.target(read.computer)
        val full = builder(target, message.tag)
            .setContentTitle(message.title)
            .setContentText(message.text)
            .setSubText(message.project)
            .setStyle(NotificationCompat.BigTextStyle().bigText(message.text))
        val news = news(target, message.tag)
        val shown = when {
            showNames -> full.setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            lockScreenHidesPrivate() ->
                full.setVisibility(NotificationCompat.VISIBILITY_PRIVATE).setPublicVersion(news.build())
            // This phone shows private content on its lock screen. Only what is "secret" stays away from
            // there, and it is then missing completely.
            isUnlocked() -> full.setVisibility(NotificationCompat.VISIBILITY_SECRET)
            else -> news
        }
        manager.notify(message.tag, ID, shown.build())
    }

    private fun lockScreenHidesPrivate(): Boolean = try {
        Settings.Secure.getInt(context.contentResolver, "lock_screen_allow_private_notifications", 1) == 0
    } catch (_: SecurityException) {
        false
    }

    private fun isUnlocked(): Boolean = !context.getSystemService(KeyguardManager::class.java).isDeviceLocked

    fun all(): List<NotificationTarget> = active().mapNotNull { targetOf(it.notification.extras) }

    fun clear(target: NotificationTarget) {
        for (shown in active()) {
            if (targetOf(shown.notification.extras)?.isAbout(target) == true) manager.cancel(shown.tag, ID)
        }
    }

    private fun active(): List<StatusBarNotification> =
        context.getSystemService(NotificationManager::class.java).activeNotifications.filter { it.id == ID }

    /** Also called as soon as the user turns notifications on, so that the phone lists them in its settings. */
    fun createChannel() {
        val channel = NotificationChannel(CHANNEL, "Agents", NotificationManager.IMPORTANCE_HIGH)
        channel.description = "An agent on your computer needs you or has finished."
        manager.createNotificationChannel(channel)
    }

    private fun news(target: NotificationTarget?, name: String) = builder(target, name)
        .setContentTitle(NotificationMessage.NEWS)
        .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)

    /** Every [name] needs an intent of its own: the system tells them apart by their action only. */
    private fun builder(target: NotificationTarget?, name: String): NotificationCompat.Builder {
        val about = target?.let(::bundleOf) ?: Bundle.EMPTY
        val open = Intent(context, MainActivity::class.java).setAction("dev.creso.edit.OPEN.$name").putExtras(about)
        return NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setAutoCancel(true)
            .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            .addExtras(about)
    }

    companion object {
        private const val CHANNEL = "agents"
        private const val ID = 2
        private const val UNREADABLE = "news"
        private const val TARGET = "dev.creso.edit.target"

        /** What the notification is about that opened the window with [intent]. */
        fun targetOf(intent: Intent): NotificationTarget? = intent
            // Opened again from the list of recent apps, long after the tap.
            .takeIf { it.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0 }
            ?.extras?.let(::targetOf)

        private fun bundleOf(target: NotificationTarget) = Bundle().apply {
            putBundle(
                TARGET,
                Bundle().apply {
                    putString("computer", target.computer)
                    putString("workspace", target.workspace)
                    putString("chat", target.chat)
                    putBoolean("approval", target.isApproval)
                },
            )
        }

        private fun targetOf(extras: Bundle): NotificationTarget? {
            val target = extras.getBundle(TARGET) ?: return null
            return NotificationTarget(
                target.getString("computer") ?: return null,
                target.getString("workspace") ?: return null,
                target.getString("chat") ?: return null,
                target.getBoolean("approval"),
            )
        }
    }
}
