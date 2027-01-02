package io.github.niklas970.borderust

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.IBinder

/** Android leaves apps in the background alone as long as this is running. */
class LinkService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == DISCONNECT) {
            val app = application as App
            app.settings.changeBackground(false)
            app.link.stop()
            stopSelf()
            return START_NOT_STICKY
        }
        startForeground(1, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        return START_NOT_STICKY
    }

    private fun notification(): Notification {
        val channel = NotificationChannel("link", getString(R.string.channel), NotificationManager.IMPORTANCE_LOW)
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        val disconnect = PendingIntent.getService(
            this, 0, Intent(this, LinkService::class.java).setAction(DISCONNECT), PendingIntent.FLAG_IMMUTABLE,
        )
        val icon = Icon.createWithResource(this, R.drawable.icon_notification)
        return Notification.Builder(this, channel.id)
            .setSmallIcon(icon)
            .setContentTitle(getString(R.string.running))
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(icon, getString(R.string.disconnect), disconnect).build())
            .build()
    }

    companion object {
        private const val DISCONNECT = "disconnect"

        /** Only works while the app is in front. */
        fun run(context: Context, on: Boolean) {
            val intent = Intent(context, LinkService::class.java)
            if (on) context.startForegroundService(intent) else context.stopService(intent)
        }
    }
}
