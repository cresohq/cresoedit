package dev.creso.edit

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import dev.creso.edit.call.CallStatus
import kotlin.time.Instant

/**
 * Keeps the app and the microphone running during a Live call, also with the screen off. It exists
 * only during a call, and its notification can end the call.
 */
class CallService : Service() {
    private var wakeLock: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        running = this
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0
        ServiceCompat.startForeground(this, NOTIFICATION, notification(), type)
        if (intent?.action == HANG_UP) onHangUp?.invoke()
        if (onHangUp == null) {
            // The call ended before the system started this.
            stopSelf()
        } else if (wakeLock == null) {
            wakeLock = getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "CresoEdit:call").apply { acquire(LONGEST_CALL_MS) }
        }
        return START_NOT_STICKY
    }

    /** The user swiped the app away. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        onHangUp?.invoke()
    }

    override fun onDestroy() {
        wakeLock?.takeIf { it.isHeld }?.release()
        running = null
        super.onDestroy()
    }

    private fun notification() = NotificationCompat.Builder(this, CHANNEL)
        .setSmallIcon(R.drawable.ic_call)
        .setContentTitle("Live call")
        .setContentText(status.label)
        // The system counts the time.
        .setUsesChronometer(since != null)
        .setShowWhen(since != null)
        .setWhen(since?.toEpochMilliseconds() ?: 0)
        .setCategory(NotificationCompat.CATEGORY_CALL)
        .setOngoing(true)
        .setSilent(true)
        .setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE))
        .addAction(
            0, "Hang Up",
            PendingIntent.getService(this, 0, Intent(this, CallService::class.java).setAction(HANG_UP), PendingIntent.FLAG_IMMUTABLE),
        )
        .build()

    companion object {
        private const val CHANNEL = "call"
        private const val NOTIFICATION = 1
        private const val HANG_UP = "dev.creso.edit.HANG_UP"
        private const val LONGEST_CALL_MS = 4 * 60 * 60 * 1000L
        private var running: CallService? = null
        private var onHangUp: (() -> Unit)? = null
        private var status = CallStatus.Connecting
        private var since: Instant? = null

        fun start(context: Context, hangUp: () -> Unit) {
            onHangUp = hangUp
            status = CallStatus.Connecting
            since = null
            val channel = NotificationChannel(CHANNEL, "Live calls", NotificationManager.IMPORTANCE_LOW)
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
            try {
                ContextCompat.startForegroundService(context, Intent(context, CallService::class.java))
            } catch (_: IllegalStateException) {
                // The app just left the screen. The call lasts as long as the system lets it.
            }
        }

        /** Changes the notification. Until the service runs, it only keeps what the first one will say. */
        fun show(context: Context, status: CallStatus, since: Instant?) {
            this.status = status
            this.since = since
            val service = running ?: return
            context.getSystemService(NotificationManager::class.java).notify(NOTIFICATION, service.notification())
        }

        fun stop() {
            onHangUp = null
            running?.stopSelf()
        }
    }
}
