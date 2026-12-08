package chat.bettermatrix.backgroundsync

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.PowerManager
import android.provider.Settings
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

/** Starts and stops background sync: see modules/background-sync/index.ts. */
class BackgroundSyncModule : Module() {
  private val context: Context
    get() = requireNotNull(appContext.reactContext) { "no React context" }.applicationContext

  override fun definition() = ModuleDefinition {
    Name("BackgroundSync")

    Function("start") { title: String, text: String, channel: String ->
      Prefs.setLabels(context, title, text, channel)
      BackgroundSyncService.start(context)
    }

    Function("stop") { BackgroundSyncService.stop(context) }

    Function("isRunning") { Prefs.running(context) }

    Function("isIgnoringBatteryOptimizations") {
      context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName)
    }

    /** Asks the system to leave the app out of battery optimisation (one system dialog). */
    Function("requestIgnoreBatteryOptimizations") {
      @Suppress("BatteryLife")
      val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${context.packageName}"))
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      context.startActivity(intent)
    }
  }
}
