package chat.bettermatrix.systemnotifications

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import java.lang.ref.WeakReference
import expo.modules.core.interfaces.Package
import expo.modules.core.interfaces.ReactActivityLifecycleListener

/** Hooks the app's activity, which notifications open (autolinked by its `Package` name). */
class SystemNotificationsPackage : Package {
  override fun createReactActivityLifecycleListeners(activityContext: Context): List<ReactActivityLifecycleListener> =
    listOf(NotificationIntents())
}

/**
 * Reads what a notification opened the activity for: Answer and a tap on a message hand their
 * action to JavaScript (the `onAction` event or the pending queue). Only intents carrying the
 * install's secret count: the activity is the launcher, which any app may start. An intent is
 * read once: not again after the activity is recreated, nor when the app is reopened from Recents.
 */
private class NotificationIntents : ReactActivityLifecycleListener {
  private var activity: WeakReference<Activity>? = null

  override fun onCreate(activity: Activity, savedInstanceState: Bundle?) {
    this.activity = WeakReference(activity)
    if (savedInstanceState == null) handle(activity, activity.intent)
  }

  override fun onNewIntent(intent: Intent): Boolean {
    activity?.get()?.let { handle(it, intent) }
    return false
  }

  private fun handle(activity: Activity, intent: Intent?) {
    intent ?: return
    if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
    val ours = Actions.isOurs(activity, intent)
    val ring = intent.getStringExtra(Actions.EXTRA_RING)
    val action = Actions.screenAction(intent.getBundleExtra(Actions.EXTRA_ACTION))
    intent.removeExtra(Actions.EXTRA_RING)
    intent.removeExtra(Actions.EXTRA_ACTION)
    intent.removeExtra(Actions.EXTRA_TOKEN)
    if (!ours || action == null) return
    // Answered: the ring stops at once rather than when JavaScript gets to it.
    if (ring != null) Notifier.endCall(activity.applicationContext, ring)
    // A tapped conversation is gone (auto-cancelled, with no delete intent): a reply finishing
    // now doesn't bring it back.
    if (action.getString("type") == "open") {
      Notifier.dismissed("${action.getString("account")}|${action.getString("roomId")}")
    }
    ActionDelivery.deliver(Actions.toMap(action))
  }
}
