package chat.bettermatrix.systemnotifications

import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.util.Log
import java.security.MessageDigest
import java.security.SecureRandom
import com.facebook.react.HeadlessJsTaskService
import com.facebook.react.bridge.Arguments
import com.facebook.react.bridge.WritableMap

/**
 * A `NotificationAction` (index.ts) as intents carry it: a bundle with the same field names,
 * `video` a boolean and every other field a string or null.
 */
internal object Actions {
  const val EXTRA_ACTION = "chat.bettermatrix.notification.action"
  /** The ring (`RingingCall.id`) an intent belongs to. */
  const val EXTRA_RING = "chat.bettermatrix.notification.ring"
  /** The conversation (`MessageNotification.conversation`) a reply answers. */
  const val EXTRA_CONVERSATION = "chat.bettermatrix.notification.conversation"
  /** The key of a reply's text in its `RemoteInput` results. */
  const val REPLY_TEXT = "text"
  /** The install's secret on intents to the app's activity, which other apps can start too. */
  const val EXTRA_TOKEN = "chat.bettermatrix.notification.token"

  /** The actions an intent to the app's activity may carry: the rest need no screen. */
  private val SCREEN_ACTIONS = setOf("answer", "open")

  /** A secret made once per install, kept in the app's private preferences. */
  @Synchronized
  fun token(context: Context): String {
    val prefs = context.getSharedPreferences("chat.bettermatrix.systemnotifications.token", Context.MODE_PRIVATE)
    prefs.getString("token", null)?.let { return it }
    val bytes = ByteArray(32).also { SecureRandom().nextBytes(it) }
    val made = bytes.joinToString("") { "%02x".format(it) }
    prefs.edit().putString("token", made).commit()
    return made
  }

  /** Whether `intent` to the app's activity came from one of our notifications. */
  fun isOurs(context: Context, intent: Intent): Boolean {
    val token = intent.getStringExtra(EXTRA_TOKEN) ?: return false
    return MessageDigest.isEqual(token.toByteArray(), token(context).toByteArray())
  }

  /** `action`, if an intent to the app's activity may carry it. */
  fun screenAction(action: Bundle?): Bundle? = action?.takeIf { it.getString("type") in SCREEN_ACTIONS }

  fun answer(account: String, roomId: String, video: Boolean) = Bundle().apply {
    putString("type", "answer")
    putString("account", account)
    putString("roomId", roomId)
    putBoolean("video", video)
  }

  fun decline(account: String, roomId: String, callId: String?) = Bundle().apply {
    putString("type", "decline")
    putString("account", account)
    putString("roomId", roomId)
    putString("callId", callId)
  }

  /** A reply without its text, which the receiver adds from the `RemoteInput`. */
  fun reply(account: String, roomId: String, threadRoot: String?, identifier: String) = Bundle().apply {
    putString("type", "reply")
    putString("account", account)
    putString("roomId", roomId)
    putString("threadRoot", threadRoot)
    putString("identifier", identifier)
  }

  fun open(account: String, roomId: String, eventId: String) = Bundle().apply {
    putString("type", "open")
    putString("account", account)
    putString("roomId", roomId)
    putString("eventId", eventId)
  }

  fun toMap(action: Bundle): Map<String, Any?> =
    action.keySet().associateWith { key ->
      if (key == "video") action.getBoolean(key) else action.getString(key)
    }

  fun toWritableMap(action: Bundle): WritableMap {
    val map = Arguments.createMap()
    for (key in action.keySet()) {
      when {
        key == "video" -> map.putBoolean(key, action.getBoolean(key))
        action.getString(key) == null -> map.putNull(key)
        else -> map.putString(key, action.getString(key))
      }
    }
    return map
  }
}

/**
 * Hands actions to JavaScript, each by exactly one path: the `onAction` event while JavaScript
 * listens, else the queue `takePendingActions` drains; actions from a receiver run the headless
 * task instead.
 */
internal object ActionDelivery {
  private const val TAG = "SystemNotifications"
  private val pending = ArrayList<Map<String, Any?>>()
  private var listener: ((Map<String, Any?>) -> Unit)? = null

  fun listen(listener: (Map<String, Any?>) -> Unit) {
    synchronized(this) { this.listener = listener }
  }

  fun stopListening(listener: (Map<String, Any?>) -> Unit) {
    synchronized(this) { if (this.listener === listener) this.listener = null }
  }

  /** An action taken through the app's screen: to the listener, else queued. */
  fun deliver(action: Map<String, Any?>) {
    val listener = synchronized(this) {
      listener ?: run {
        pending.add(action)
        null
      }
    }
    listener?.invoke(action)
  }

  fun take(): List<Map<String, Any?>> = synchronized(this) {
    val taken = pending.toList()
    pending.clear()
    taken
  }

  /**
   * An action taken without a screen (Reply, Decline): runs the headless task, which starts the
   * app's JavaScript when it isn't running. Queued when the service can't start.
   */
  fun runTask(context: Context, action: Bundle) {
    val intent = Intent(context, NotificationActionTaskService::class.java)
      .putExtra(Actions.EXTRA_ACTION, action)
    try {
      // The lock once the service is sure to start, which lets it go when its task is done.
      if (context.startService(intent) != null) HeadlessJsTaskService.acquireWakeLockNow(context)
    } catch (error: IllegalStateException) {
      // Not allowed to start a service from the background: JavaScript takes it at next start.
      Log.w(TAG, "the notification action's task didn't start", error)
      synchronized(this) { pending.add(Actions.toMap(action)) }
    }
  }
}
