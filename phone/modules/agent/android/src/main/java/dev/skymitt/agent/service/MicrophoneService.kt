package dev.skymitt.agent.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import dev.skymitt.agent.R

/**
 * Android lets an app listen in the background only with a notice that the user
 * sees. It begins while our app is open. The conductor opens and closes the
 * microphone itself, and the cloud shows when it is open.
 */
internal class MicrophoneService : Service() {
  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == END) {
      AgentService.current?.endSession()
      stopSelf()
      return START_NOT_STICKY
    }
    val channel = NotificationChannel(CHANNEL, getString(R.string.agent_channel), NotificationManager.IMPORTANCE_LOW)
    getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    val end = PendingIntent.getService(
      this, 0, Intent(this, MicrophoneService::class.java).setAction(END), PendingIntent.FLAG_IMMUTABLE,
    )
    val app = packageManager.getLaunchIntentForPackage(packageName)
      ?.let { PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE) }
    val notice = Notification.Builder(this, CHANNEL)
      .setContentIntent(app)
      .setColor(getColor(R.color.agent_sky))
      .setSmallIcon(R.drawable.agent_notice)
      .setContentTitle(getString(R.string.agent_notice))
      .setOngoing(true)
      .addAction(Notification.Action.Builder(null, getString(R.string.agent_end), end).build())
      .build()
    startForeground(NOTICE, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
    return START_NOT_STICKY
  }

  companion object {
    private const val CHANNEL = "session"
    private const val NOTICE = 1
    private const val END = "end"

    fun begin(context: Context) {
      context.startForegroundService(Intent(context, MicrophoneService::class.java))
    }

    fun end(context: Context) {
      context.stopService(Intent(context, MicrophoneService::class.java))
    }
  }
}
