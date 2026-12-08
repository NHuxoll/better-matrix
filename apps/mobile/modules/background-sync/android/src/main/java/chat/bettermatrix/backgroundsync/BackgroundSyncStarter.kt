package chat.bettermatrix.backgroundsync

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log

/** Starts background sync again after a reboot or an update, when it ran before. */
class BackgroundSyncStarter : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
    if (!Prefs.running(context)) return
    try {
      BackgroundSyncService.start(context)
    } catch (e: Exception) {
      Log.w("BackgroundSync", "couldn't start after ${intent.action}", e)
    }
  }
}
