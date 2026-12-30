package dev.creso.edit

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import dev.creso.edit.logic.NotificationMessage
import dev.creso.edit.logic.NotificationTarget
import dev.creso.edit.logic.ReadNotification

/** The notifications from computers in the notification shade. */
class ShownNotifications(private val context: Context) {
    private val manager = NotificationManagerCompat.from(context)

    /** Whether the user lets the app show them. */
    fun areAllowed(showNames: Boolean): Boolean = manager.areNotificationsEnabled() &&
        manager.getNotificationChannel(channelOf(showNames))?.importance != NotificationManager.IMPORTANCE_NONE

    /** Shows [read], or only that there is news when it could not be read. */
    @SuppressLint("MissingPermission") // Nothing is shown without it, and nothing fails.
    fun show(read: ReadNotification?, showNames: Boolean) {
        if (!manager.areNotificationsEnabled()) return
        createChannel(showNames)
        val message = read?.message
        val target = message?.target(read.computer)
        val news = builder(target, message?.tag, showNames).setContentTitle(NotificationMessage.NEWS)
        val shown = if (message == null) news else {
            builder(target, message.tag, showNames)
                .setContentTitle(message.title)
                .setContentText(message.text)
                .setSubText(message.project)
                .setStyle(NotificationCompat.BigTextStyle().bigText(message.text))
                .setPublicVersion(news.build())
                .setVisibility(if (showNames) NotificationCompat.VISIBILITY_PUBLIC else NotificationCompat.VISIBILITY_PRIVATE)
        }
        manager.notify(message?.tag ?: UNREADABLE, ID, shown.build())
    }

    fun all(): List<NotificationTarget> = active().mapNotNull { (_, notification) -> targetOf(notification.extras) }

    fun clear(target: NotificationTarget) {
        for ((tag, notification) in active()) {
            if (targetOf(notification.extras)?.isAbout(target) == true) manager.cancel(tag, ID)
        }
    }

    private fun active(): List<Pair<String?, Notification>> = context.getSystemService(NotificationManager::class.java)
        .activeNotifications.filter { it.id == ID }.map { it.tag to it.notification }

    /**
     * Also called as soon as the user turns notifications on, so that the sound can be chosen in the settings
     * of the phone. Only a channel can hide names on a lock screen that otherwise shows everything, and it
     * cannot be changed later, so there are two.
     */
    fun createChannel(showNames: Boolean) {
        val name = if (showNames) "Agents, names on the lock screen" else "Agents"
        val channel = NotificationChannel(channelOf(showNames), name, NotificationManager.IMPORTANCE_HIGH)
        channel.description = "An agent on your computer needs you or has finished."
        if (!showNames) channel.lockscreenVisibility = Notification.VISIBILITY_PRIVATE
        manager.createNotificationChannel(channel)
    }

    private fun channelOf(showNames: Boolean) = if (showNames) "agents_names" else "agents"

    private fun builder(target: NotificationTarget?, tag: String?, showNames: Boolean): NotificationCompat.Builder {
        val open = Intent(context, MainActivity::class.java).setAction("$OPEN.${tag.orEmpty()}")
        if (target != null) open.putExtra(TARGET, bundleOf(target))
        return NotificationCompat.Builder(context, channelOf(showNames))
            .setSmallIcon(R.drawable.ic_notification)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setAutoCancel(true)
            .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            .apply { if (target != null) addExtras(Bundle().apply { putBundle(TARGET, bundleOf(target)) }) }
    }

    companion object {
        private const val ID = 2
        private const val UNREADABLE = "news"
        private const val OPEN = "dev.creso.edit.OPEN"
        private const val TARGET = "dev.creso.edit.target"

        /** What the notification is about that opened the window with [intent]. */
        fun targetOf(intent: Intent): NotificationTarget? = intent
            // Opened again from the list of recent apps, long after the tap.
            .takeIf { it.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0 }
            ?.extras?.let(::targetOf)

        private fun bundleOf(target: NotificationTarget) = Bundle().apply {
            putString("computer", target.computer)
            putString("workspace", target.workspace)
            putString("chat", target.chat)
            putBoolean("approval", target.isApproval)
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
