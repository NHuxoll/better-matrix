package chat.bettermatrix.systemnotifications

import android.content.Intent
import com.facebook.react.HeadlessJsTaskService
import com.facebook.react.jstasks.HeadlessJsTaskConfig

/**
 * Runs a notification's action in JavaScript (`BetterMatrixNotificationAction`, registered with
 * `AppRegistry.registerHeadlessTask`), starting the React host when the app isn't running. The
 * task's data is the action, with `NotificationAction`'s field names.
 */
class NotificationActionTaskService : HeadlessJsTaskService() {
  override fun getTaskConfig(intent: Intent?): HeadlessJsTaskConfig? {
    val action = intent?.getBundleExtra(Actions.EXTRA_ACTION) ?: return null
    // Allowed in the foreground too: a reply from the shade while the app is open runs the same.
    return HeadlessJsTaskConfig(TASK, Actions.toWritableMap(action), TIMEOUT_MS, true)
  }

  companion object {
    /** `NOTIFICATION_ACTION_TASK` in index.ts. */
    const val TASK = "BetterMatrixNotificationAction"
    /** A reply without the engine opens the account's store and sends: up to about 25 s. */
    private const val TIMEOUT_MS = 60_000L
  }
}
