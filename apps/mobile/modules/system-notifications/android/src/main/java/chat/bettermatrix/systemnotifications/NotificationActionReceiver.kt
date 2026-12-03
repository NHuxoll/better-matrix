package chat.bettermatrix.systemnotifications

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.app.RemoteInput

/**
 * Reply and Decline, which bring no screen up: the reply's conversation is posted again at once
 * (so the system's spinner stops), a declined ring's notification goes, and the action runs as the
 * headless task (only there, so JavaScript acts on it once). Also hears a conversation swiped
 * away (`Notifier.dismissed`).
 */
class NotificationActionReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    if (intent.action == ACTION_DISMISSED) {
      intent.getStringExtra(Actions.EXTRA_CONVERSATION)?.let { Notifier.dismissed(it) }
      return
    }
    val action = intent.getBundleExtra(Actions.EXTRA_ACTION) ?: return
    when (intent.action) {
      ACTION_REPLY -> {
        val conversation = intent.getStringExtra(Actions.EXTRA_CONVERSATION)
        val text = RemoteInput.getResultsFromIntent(intent)
          ?.getCharSequence(Actions.REPLY_TEXT)
          ?.toString()
          ?.trim()
          .orEmpty()
        // The spinner stops now; the reply joins the conversation once it went (`showReply`).
        if (conversation != null) Notifier.showReply(context, conversation, null)
        if (text.isEmpty()) return
        action.putString("text", text)
        // One per reply typed: Android redelivering the task after the app died sends it once.
        action.putString("transactionId", java.util.UUID.randomUUID().toString())
      }
      ACTION_DECLINE -> {
        intent.getStringExtra(Actions.EXTRA_RING)?.let { Notifier.endCall(context, it) }
      }
      else -> return
    }
    ActionDelivery.runTask(context, action)
  }

  companion object {
    const val ACTION_REPLY = "chat.bettermatrix.notification.REPLY"
    const val ACTION_DECLINE = "chat.bettermatrix.notification.DECLINE"
    const val ACTION_DISMISSED = "chat.bettermatrix.notification.DISMISSED"
  }
}
