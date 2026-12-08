package chat.bettermatrix.unifiedpush

import android.content.Context
import android.content.Intent
import android.util.Log
import com.facebook.react.HeadlessJsTaskService
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/**
 * The distributor's side of UnifiedPush: the endpoint the homeservers' pushers post to (through
 * the distributor server's Matrix gateway), and each push, which is the homeserver's notify body
 * (`event_id_only`). A push runs in JavaScript like an FCM push does (src/engine/unifiedPush.ts).
 */
class MatrixPushService : PushService() {
  override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
    Endpoint.set(this, endpoint.url)
  }

  override fun onMessage(message: PushMessage, instance: String) {
    // The distributor raised the app to the foreground for a few seconds: a service may start.
    try {
      val intent = Intent(this, UnifiedPushTaskService::class.java)
        .putExtra(UnifiedPushTaskService.EXTRA_MESSAGE, String(message.content, Charsets.UTF_8))
      startService(intent)
      HeadlessJsTaskService.acquireWakeLockNow(this)
    } catch (e: Exception) {
      Log.w("UnifiedPush", "couldn't hand a push to JavaScript", e)
    }
  }

  override fun onRegistrationFailed(reason: FailedReason, instance: String) {
    Log.w("UnifiedPush", "registration failed: $reason")
    Endpoint.set(this, null)
  }

  override fun onUnregistered(instance: String) {
    Endpoint.set(this, null)
  }
}

/** This device's endpoint, kept for JavaScript started later, and told to the running module. */
internal object Endpoint {
  private const val FILE = "unified_push"

  @Volatile var listener: ((String?) -> Unit)? = null

  fun get(context: Context): String? =
    context.getSharedPreferences(FILE, Context.MODE_PRIVATE).getString("endpoint", null)

  fun set(context: Context, url: String?) {
    context.getSharedPreferences(FILE, Context.MODE_PRIVATE).edit().putString("endpoint", url).apply()
    listener?.invoke(url)
  }
}
