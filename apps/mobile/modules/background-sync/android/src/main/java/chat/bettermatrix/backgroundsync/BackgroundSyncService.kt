package chat.bettermatrix.backgroundsync

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import com.facebook.react.ReactApplication
import com.facebook.react.bridge.Arguments
import com.facebook.react.bridge.ReactContext
import com.facebook.react.bridge.UiThreadUtil
import com.facebook.react.jstasks.HeadlessJsTaskConfig
import com.facebook.react.jstasks.HeadlessJsTaskContext
import com.facebook.react.jstasks.HeadlessJsTaskEventListener

/**
 * Background sync without push: a foreground service (type remoteMessaging) that keeps the app's
 * process, and with it the engine's sync, alive while no screen is up. It runs the JavaScript task
 * `BetterMatrixBackgroundSync` (src/engine/backgroundSync.ts) for as long as it runs: the task
 * boots the engine when the app wasn't running (after a reboot, or Android ended the process),
 * and an active headless task keeps React Native's timers going in the background. No wake lock:
 * the sync's long poll wakes the phone when the server answers.
 */
class BackgroundSyncService : Service(), HeadlessJsTaskEventListener {
  private var taskId: Int? = null
  private var context: ReactContext? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == ACTION_STOP) {
      Prefs.setRunning(this, false)
      ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
      stopSelf()
      return START_NOT_STICKY
    }
    try {
      ServiceCompat.startForeground(
        this,
        NOTIFICATION_ID,
        notification(),
        if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_REMOTE_MESSAGING else 0,
      )
    } catch (e: Exception) {
      // Android refused a foreground service from here (a restart in the background on newer
      // versions): the next launch of the app starts it again.
      Log.w(TAG, "couldn't start in the foreground", e)
      stopSelf()
      return START_NOT_STICKY
    }
    Prefs.setRunning(this, true)
    UiThreadUtil.runOnUiThread { startTask() }
    return START_STICKY
  }

  private val handler = Handler(Looper.getMainLooper())
  private var attempts = 0
  private var hostStarted = false

  /**
   * Starts the JavaScript task once React Native runs. HeadlessJsTaskContext hands out a task ID
   * even while the instance is still starting, and then never runs the task: so look until
   * `hasActiveReactInstance`, starting the host when the app wasn't running.
   */
  private fun startTask() {
    if (taskId != null) return
    val host = (application as? ReactApplication)?.reactHost ?: return
    val current = host.currentReactContext
    if (current != null && current.hasActiveReactInstance()) {
      runTask(current)
      return
    }
    if (current == null && !hostStarted) {
      hostStarted = true
      host.start()
    }
    if (++attempts > MAX_ATTEMPTS) {
      Log.w(TAG, "React Native didn't start; the sync task waits for the next start")
      return
    }
    handler.postDelayed({ startTask() }, RETRY_MS)
  }

  private fun runTask(reactContext: ReactContext) {
    if (taskId != null) return
    try {
      val tasks = HeadlessJsTaskContext.getInstance(reactContext)
      tasks.addTaskEventListener(this)
      // No timeout: the task lasts as long as the service. Allowed in front: it keeps running
      // while the user opens and leaves the app.
      taskId = tasks.startTask(HeadlessJsTaskConfig(TASK, Arguments.createMap(), 0, true))
      context = reactContext
      attempts = 0
    } catch (e: Exception) {
      Log.w(TAG, "couldn't start the sync task", e)
      if (++attempts <= MAX_ATTEMPTS) handler.postDelayed({ startTask() }, RETRY_MS)
    }
  }

  override fun onHeadlessJsTaskStart(taskId: Int) = Unit

  override fun onHeadlessJsTaskFinish(taskId: Int) {
    if (taskId == this.taskId) this.taskId = null
  }

  override fun onDestroy() {
    handler.removeCallbacksAndMessages(null)
    val id = taskId
    val reactContext = context
    if (reactContext != null) {
      val tasks = HeadlessJsTaskContext.getInstance(reactContext)
      tasks.removeTaskEventListener(this)
      if (id != null) UiThreadUtil.runOnUiThread { if (tasks.isTaskRunning(id)) tasks.finishTask(id) }
    }
    taskId = null
    context = null
    super.onDestroy()
  }

  private fun notification(): Notification {
    val manager = getSystemService(NotificationManager::class.java)
    if (Build.VERSION.SDK_INT >= 26 && manager.getNotificationChannel(CHANNEL) == null) {
      manager.createNotificationChannel(
        NotificationChannel(CHANNEL, Prefs.channel(this), NotificationManager.IMPORTANCE_MIN).apply {
          setShowBadge(false)
        },
      )
    }
    val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
      PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }
    val icon = resources.getIdentifier("bm_notification_icon", "drawable", packageName)
      .takeIf { it != 0 } ?: applicationInfo.icon
    return NotificationCompat.Builder(this, CHANNEL)
      .setSmallIcon(icon)
      .setContentTitle(Prefs.title(this))
      .setContentText(Prefs.text(this))
      .setContentIntent(open)
      .setOngoing(true)
      .setShowWhen(false)
      .setPriority(NotificationCompat.PRIORITY_MIN)
      .setCategory(NotificationCompat.CATEGORY_SERVICE)
      .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
      .build()
  }

  companion object {
    /** `BACKGROUND_SYNC_TASK` in modules/background-sync/index.ts. */
    const val TASK = "BetterMatrixBackgroundSync"
    const val ACTION_STOP = "chat.bettermatrix.backgroundsync.STOP"
    private const val CHANNEL = "background-sync"
    private const val NOTIFICATION_ID = 7301
    private const val TAG = "BackgroundSync"
    private const val RETRY_MS = 500L
    /** About a minute of waiting for React Native. */
    private const val MAX_ATTEMPTS = 120

    fun start(context: Context) {
      val intent = Intent(context, BackgroundSyncService::class.java)
      if (Build.VERSION.SDK_INT >= 26) context.startForegroundService(intent) else context.startService(intent)
    }

    fun stop(context: Context) {
      Prefs.setRunning(context, false)
      context.stopService(Intent(context, BackgroundSyncService::class.java))
    }
  }
}
