package chat.bettermatrix.systemnotifications

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.RingtoneManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.graphics.drawable.IconCompat

/** `ActionLabels` in index.ts, kept so a receiver in a cold process can word a notification. */
internal data class Labels(
  val reply: String = "Reply",
  val replyInThread: String = "Reply in thread",
  val placeholder: String = "Message",
  val send: String = "Send",
  val answer: String = "Answer",
  val answerVideo: String = "Video",
  val decline: String = "Decline",
  val incomingCall: String = "Incoming call",
  val incomingVideoCall: String = "Incoming video call",
  val you: String = "You",
  val callsChannel: String = "Calls",
  val silentCallsChannel: String = "Calls without sound",
  val messagesChannel: String = "Messages",
) {
  fun save(context: Context) {
    prefs(context).edit()
      .putString("reply", reply)
      .putString("replyInThread", replyInThread)
      .putString("placeholder", placeholder)
      .putString("send", send)
      .putString("answer", answer)
      .putString("answerVideo", answerVideo)
      .putString("decline", decline)
      .putString("incomingCall", incomingCall)
      .putString("incomingVideoCall", incomingVideoCall)
      .putString("you", you)
      .putString("callsChannel", callsChannel)
      .putString("silentCallsChannel", silentCallsChannel)
      .putString("messagesChannel", messagesChannel)
      .apply()
  }

  companion object {
    private fun prefs(context: Context) =
      context.getSharedPreferences("chat.bettermatrix.systemnotifications", Context.MODE_PRIVATE)

    fun load(context: Context): Labels {
      val prefs = prefs(context)
      val defaults = Labels()
      fun get(key: String, default: String) = prefs.getString(key, null) ?: default
      return Labels(
        reply = get("reply", defaults.reply),
        replyInThread = get("replyInThread", defaults.replyInThread),
        placeholder = get("placeholder", defaults.placeholder),
        send = get("send", defaults.send),
        answer = get("answer", defaults.answer),
        answerVideo = get("answerVideo", defaults.answerVideo),
        decline = get("decline", defaults.decline),
        incomingCall = get("incomingCall", defaults.incomingCall),
        incomingVideoCall = get("incomingVideoCall", defaults.incomingVideoCall),
        you = get("you", defaults.you),
        callsChannel = get("callsChannel", defaults.callsChannel),
        silentCallsChannel = get("silentCallsChannel", defaults.silentCallsChannel),
        messagesChannel = get("messagesChannel", defaults.messagesChannel),
      )
    }
  }
}

/** `RingingCall` in index.ts. */
internal data class RingingCall(
  val id: String,
  val account: String,
  val roomId: String,
  val callerId: String,
  val callerName: String,
  val picture: String?,
  val video: Boolean,
  val untilMs: Long,
  val callId: String?,
  /** Rings without sound: the user turned ring sounds off. */
  val silent: Boolean = false,
)

/** `MessageNotification` in index.ts. */
internal data class MessageNotification(
  val identifier: String,
  val conversation: String,
  val account: String,
  val roomId: String,
  val eventId: String,
  val threadRoot: String?,
  val group: String?,
  val senderId: String,
  val senderName: String,
  val body: String,
  val picture: String?,
  val timestampMs: Long,
  /** Already alerted for (a provisional notification it replaces): it doesn't buzz again. */
  val quiet: Boolean = false,
)

/**
 * What a conversation's notification was last posted for, kept in its extras: a reply re-posts
 * it with the same buttons.
 */
private data class Conversation(
  val conversation: String,
  val identifier: String,
  val account: String,
  val roomId: String,
  val eventId: String,
  val threadRoot: String?,
  val group: String?,
  val timestampMs: Long,
) {
  fun toBundle() = Bundle().apply {
    putString("conversation", conversation)
    putString("identifier", identifier)
    putString("account", account)
    putString("roomId", roomId)
    putString("eventId", eventId)
    putString("threadRoot", threadRoot)
    putString("group", group)
    putLong("timestampMs", timestampMs)
  }

  companion object {
    fun of(message: MessageNotification) = Conversation(
      conversation = message.conversation,
      identifier = message.identifier,
      account = message.account,
      roomId = message.roomId,
      eventId = message.eventId,
      threadRoot = message.threadRoot,
      group = message.group,
      timestampMs = message.timestampMs,
    )

    fun from(bundle: Bundle?): Conversation? {
      bundle ?: return null
      return Conversation(
        conversation = bundle.getString("conversation") ?: return null,
        identifier = bundle.getString("identifier") ?: return null,
        account = bundle.getString("account") ?: return null,
        roomId = bundle.getString("roomId") ?: return null,
        eventId = bundle.getString("eventId") ?: return null,
        threadRoot = bundle.getString("threadRoot"),
        group = bundle.getString("group"),
        timestampMs = bundle.getLong("timestampMs"),
      )
    }
  }
}

/** Posts and takes down the module's notifications. */
internal object Notifier {
  private const val CALLS_CHANNEL = "calls"
  /**
   * Rings with ring sounds off: its own channel, high importance without sound or vibration.
   * `setSilent` would put the notification in a group whose alert behaviour keeps SystemUI from
   * showing its full-screen intent, so a locked phone would get no call screen.
   */
  private const val SILENT_CALLS_CHANNEL = "calls_silent"
  /** The channel expo-notifications posts messages on too (src/engine/notifications.ts). */
  private const val MESSAGES_CHANNEL = "messages"
  /** A ring's notification: tag `RingingCall.id`. */
  private const val CALL_ID = 1
  /** A conversation's notification: tag `MessageNotification.conversation`. */
  private const val MESSAGE_ID = 2
  /** A message's `MessageNotification.identifier`, in its `MessagingStyle.Message` extras. */
  private const val MESSAGE_IDENTIFIER = "chat.bettermatrix.identifier"
  /** The `Conversation` a notification was posted for, in its extras. */
  private const val CONVERSATION = "chat.bettermatrix.conversation"
  /** Opens the app's activity for a notification (an explicit intent, so it reaches onNewIntent). */
  private const val ACTION_OPEN = "chat.bettermatrix.notification.OPEN"
  /** The largest side of a picture shown in a notification, in pixels. */
  private const val PICTURE_SIZE = 256

  fun setLabels(context: Context, labels: Labels) {
    labels.save(context)
    createChannels(context, labels)
  }

  /** (Re)creates the channels; an existing channel only takes the new name. */
  private fun createChannels(context: Context, labels: Labels) {
    val manager = context.getSystemService(NotificationManager::class.java)
    val calls = NotificationChannel(CALLS_CHANNEL, labels.callsChannel, NotificationManager.IMPORTANCE_HIGH).apply {
      setSound(
        RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE),
        AudioAttributes.Builder()
          .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
          .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
          .build(),
      )
      enableVibration(true)
      vibrationPattern = longArrayOf(0, 1000, 1000)
      lockscreenVisibility = Notification.VISIBILITY_PUBLIC
    }
    val silentCalls = NotificationChannel(SILENT_CALLS_CHANNEL, labels.silentCallsChannel, NotificationManager.IMPORTANCE_HIGH).apply {
      setSound(null, null)
      enableVibration(false)
      lockscreenVisibility = Notification.VISIBILITY_PUBLIC
    }
    val messages = NotificationChannel(MESSAGES_CHANNEL, labels.messagesChannel, NotificationManager.IMPORTANCE_HIGH)
    manager.createNotificationChannels(listOf(calls, silentCalls, messages))
  }

  private fun ensureChannels(context: Context, labels: Labels) {
    val manager = context.getSystemService(NotificationManager::class.java)
    if (listOf(CALLS_CHANNEL, SILENT_CALLS_CHANNEL, MESSAGES_CHANNEL).any { manager.getNotificationChannel(it) == null }) {
      createChannels(context, labels)
    }
  }

  fun canRingFullScreen(context: Context): Boolean =
    if (Build.VERSION.SDK_INT >= 34) {
      context.getSystemService(NotificationManager::class.java).canUseFullScreenIntent()
    } else {
      true
    }

  // ----- Calls ---------------------------------------------------------------------------------

  /**
   * Rings this process posted, by ID, until when they ring: Android's own list
   * (`activeNotifications`) lags `notify` by a moment.
   */
  private val rung = HashMap<String, Long>()

  /**
   * Whether ring `id` is up already: the same ring heard twice (its push, then the sync) isn't
   * posted again, which would ring it again or, alerting once, stop its ringtone.
   */
  private fun ringing(context: Context, id: String): Boolean {
    if ((rung[id] ?: 0L) > System.currentTimeMillis()) return true
    val manager = context.getSystemService(NotificationManager::class.java) ?: return false
    return manager.activeNotifications.any { it.tag == id && it.id == CALL_ID }
  }

  @Synchronized
  @SuppressLint("MissingPermission")
  fun showCall(context: Context, call: RingingCall) {
    val left = call.untilMs - System.currentTimeMillis()
    if (left <= 0 || ringing(context, call.id)) return
    val labels = Labels.load(context)
    ensureChannels(context, labels)
    val caller = Person.Builder()
      .setKey(call.callerId)
      .setName(call.callerName.ifBlank { call.callerId })
      .setIcon(picture(call.picture))
      .setImportant(true)
      .build()
    val decline = PendingIntent.getBroadcast(
      context,
      requestCode(call.id, "decline"),
      declineIntent(context, call),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    val answer = openApp(context, requestCode(call.id, "answer"), call.id, Actions.answer(call.account, call.roomId, false))
    // A tap opens the app, its ring card up.
    val open = openApp(context, requestCode(call.id, "open"), null, null)
    // Over the lock screen: the ring's own screen, not the app.
    val ring = PendingIntent.getActivity(
      context,
      requestCode(call.id, "ring"),
      RingActivity.intent(context, call),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    val builder = NotificationCompat.Builder(context, if (call.silent) SILENT_CALLS_CHANNEL else CALLS_CHANNEL)
      .setSmallIcon(smallIcon(context))
      .setStyle(NotificationCompat.CallStyle.forIncomingCall(caller, decline, answer))
      .setContentTitle(caller.name)
      .setContentText(if (call.video) labels.incomingVideoCall else labels.incomingCall)
      .setCategory(NotificationCompat.CATEGORY_CALL)
      .setPriority(NotificationCompat.PRIORITY_MAX)
      .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
      .setOngoing(true)
      .setAutoCancel(false)
      .setContentIntent(open)
      .setFullScreenIntent(ring, true)
      .setTimeoutAfter(left)
    if (call.video) {
      // CallStyle's one extra button: as the app's ring card, Answer joins with voice and a
      // video call also offers its camera.
      val video = openApp(context, requestCode(call.id, "video"), call.id, Actions.answer(call.account, call.roomId, true))
      builder.addAction(NotificationCompat.Action.Builder(null as IconCompat?, labels.answerVideo, video).build())
    }
    val notification = builder.build()
    if (!call.silent) notification.flags = notification.flags or Notification.FLAG_INSISTENT
    val manager = NotificationManagerCompat.from(context)
    if (manager.areNotificationsEnabled()) {
      manager.notify(call.id, CALL_ID, notification)
      rung[call.id] = call.untilMs
    }
  }

  /** Takes ring `id` down; a call there again rings anew. */
  @Synchronized
  fun endCall(context: Context, id: String) {
    rung.remove(id)
    NotificationManagerCompat.from(context).cancel(id, CALL_ID)
    RingScreen.release(id)
  }

  // ----- Messages ------------------------------------------------------------------------------

  /** A conversation as this process last posted it. */
  private class Posted(
    val last: Conversation,
    val messages: List<NotificationCompat.MessagingStyle.Message>,
    val atMs: Long,
  )

  /**
   * Each conversation as last posted: Android's own copy (`activeNotifications`) lags `notify`
   * by a moment, so a message posted right after another would otherwise drop it.
   */
  private val posted = HashMap<String, Posted>()
  private const val LAG_MS = 3_000L

  private fun recent(conversation: String): Posted? =
    posted[conversation]?.takeIf { SystemClock.elapsedRealtime() - it.atMs < LAG_MS }

  @Synchronized
  fun showMessage(context: Context, message: MessageNotification) {
    val labels = Labels.load(context)
    ensureChannels(context, labels)
    val style = conversationStyle(context, message.conversation, labels)
    // The same event again (a push delivered twice, or the engine after a push whose runtime has
    // gone, so the app's own memory of it went too) is already shown: in its place, and quiet.
    if (style.shows(message.identifier)) return
    val sender = Person.Builder()
      .setKey(message.senderId)
      .setName(message.senderName.ifBlank { message.senderId })
      .setIcon(picture(message.picture))
      .build()
    val added = NotificationCompat.MessagingStyle.Message(message.body, message.timestampMs, sender)
    added.extras.putString(MESSAGE_IDENTIFIER, message.identifier)
    // One older than the conversation's newest (a generic one read late) takes its place in
    // time, and the newest keeps the tap and the replies.
    val later = style.messages.indexOfFirst { it.timestamp > message.timestampMs }
    if (later >= 0) style.messages.add(later, added) else style.addMessage(added)
    val newest = recent(message.conversation)?.last
      ?: Conversation.from(active(context, message.conversation)?.extras?.getBundle(CONVERSATION))
    val last = newest?.takeIf { it.timestampMs > message.timestampMs } ?: Conversation.of(message)
    post(context, last, style, labels, alert = !message.quiet)
  }

  /**
   * After a reply from the notification: its conversation again with the user's `text` (none when
   * empty), so the system's spinner stops. False when the notification is gone (tapped or
   * swiped away meanwhile).
   */
  @Synchronized
  fun showReply(context: Context, conversation: String, text: String?): Boolean {
    val last = recent(conversation)?.last
      ?: Conversation.from(active(context, conversation)?.extras?.getBundle(CONVERSATION))
      ?: return false
    val labels = Labels.load(context)
    val style = conversationStyle(context, conversation, labels)
    if (text != null) {
      style.addMessage(NotificationCompat.MessagingStyle.Message(text, System.currentTimeMillis(), null as Person?))
    }
    post(context, last, style, labels, alert = false)
    return true
  }

  /** Whether the conversation's notification shows the message `identifier`. */
  @Synchronized
  fun showsMessage(context: Context, conversation: String, identifier: String): Boolean =
    conversationStyle(context, conversation, Labels.load(context)).shows(identifier)

  private fun NotificationCompat.MessagingStyle.shows(identifier: String): Boolean =
    messages.any { it.extras.getString(MESSAGE_IDENTIFIER) == identifier }

  @Synchronized
  fun clearConversation(context: Context, conversation: String) {
    posted.remove(conversation)
    NotificationManagerCompat.from(context).cancel(conversation, MESSAGE_ID)
  }

  /** The conversation's messages shown so far, under a user named in today's language. */
  private fun conversationStyle(context: Context, conversation: String, labels: Labels): NotificationCompat.MessagingStyle {
    val you = Person.Builder().setKey("you").setName(labels.you).build()
    val style = NotificationCompat.MessagingStyle(you)
    recent(conversation)?.let { recent ->
      for (message in recent.messages) style.addMessage(message)
      return style
    }
    val shown = active(context, conversation) ?: return style
    val earlier = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(shown) ?: return style
    for (message in earlier.messages) style.addMessage(message)
    return style
  }

  private fun active(context: Context, conversation: String): Notification? =
    context.getSystemService(NotificationManager::class.java)
      .activeNotifications
      .firstOrNull { it.tag == conversation && it.id == MESSAGE_ID }
      ?.notification

  @SuppressLint("MissingPermission")
  private fun post(
    context: Context,
    last: Conversation,
    style: NotificationCompat.MessagingStyle,
    labels: Labels,
    alert: Boolean,
  ) {
    style.setConversationTitle(last.group)
    style.setGroupConversation(last.group != null)
    val open = openApp(context, requestCode(last.identifier, "open"), null, Actions.open(last.account, last.roomId, last.eventId))
    val builder = NotificationCompat.Builder(context, MESSAGES_CHANNEL)
      .setSmallIcon(smallIcon(context))
      .setStyle(style)
      .setCategory(NotificationCompat.CATEGORY_MESSAGE)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setWhen(last.timestampMs)
      .setShowWhen(true)
      .setAutoCancel(true)
      // A re-post after a reply, or one replacing a generic notification already alerted for
      // (another identity, which only-alert-once doesn't cover), mustn't buzz again.
      .setOnlyAlertOnce(!alert)
      .setSilent(!alert)
      .setContentIntent(open)
      .setDeleteIntent(dismissedIntent(context, last.conversation))
      .addExtras(Bundle().apply { putBundle(CONVERSATION, last.toBundle()) })
      .addAction(replyAction(context, last, labels.reply, labels, last.threadRoot, "reply"))
    if (last.threadRoot == null) {
      builder.addAction(replyAction(context, last, labels.replyInThread, labels, last.eventId, "thread"))
    }
    val manager = NotificationManagerCompat.from(context)
    if (!manager.areNotificationsEnabled()) return
    manager.notify(last.conversation, MESSAGE_ID, builder.build())
    val entry = Posted(last, style.messages.toList(), SystemClock.elapsedRealtime())
    posted[last.conversation] = entry
    // Kept only while the system's copy may lag, then let go (with its pictures).
    Handler(Looper.getMainLooper()).postDelayed({ forget(last.conversation, entry) }, LAG_MS)
  }

  @Synchronized
  private fun forget(conversation: String, entry: Posted) {
    if (posted[conversation] === entry) posted.remove(conversation)
  }

  /**
   * The user swiped the conversation away or tapped it: a reply finishing now doesn't bring it
   * back (`MessageNotification.conversation`, `account|room`).
   */
  @Synchronized
  fun dismissed(conversation: String) {
    posted.remove(conversation)
  }

  private fun dismissedIntent(context: Context, conversation: String): PendingIntent =
    PendingIntent.getBroadcast(
      context,
      requestCode(conversation, "dismissed"),
      Intent(context, NotificationActionReceiver::class.java)
        .setAction(NotificationActionReceiver.ACTION_DISMISSED)
        .putExtra(Actions.EXTRA_CONVERSATION, conversation),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

  /** A reply box answering in `threadRoot` (null: the conversation itself). */
  private fun replyAction(
    context: Context,
    last: Conversation,
    title: String,
    labels: Labels,
    threadRoot: String?,
    kind: String,
  ): NotificationCompat.Action {
    val intent = Intent(context, NotificationActionReceiver::class.java)
      .setAction(NotificationActionReceiver.ACTION_REPLY)
      .putExtra(Actions.EXTRA_ACTION, Actions.reply(last.account, last.roomId, threadRoot, last.identifier))
      .putExtra(Actions.EXTRA_CONVERSATION, last.conversation)
    // Mutable: the system adds the RemoteInput's text.
    val flags = PendingIntent.FLAG_UPDATE_CURRENT or
      (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
    // Per message: a newer one mustn't retarget a reply already being typed into this one.
    val pending = PendingIntent.getBroadcast(context, requestCode(last.identifier, kind), intent, flags)
    val input = RemoteInput.Builder(Actions.REPLY_TEXT).setLabel(labels.placeholder).build()
    return NotificationCompat.Action.Builder(null as IconCompat?, title, pending)
      .addRemoteInput(input)
      .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
      .setShowsUserInterface(false)
      .setAllowGeneratedReplies(kind == "reply")
      .build()
  }

  // ----- Shared --------------------------------------------------------------------------------

  /**
   * Opens the app's own activity carrying `action` (and the ring it is about), straight from the
   * notification: Android 12+ forbids starting activities from a receiver.
   */
  private fun openApp(context: Context, requestCode: Int, ring: String?, action: Bundle?): PendingIntent =
    PendingIntent.getActivity(
      context,
      requestCode,
      openAppIntent(context, ring, action),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

  /**
   * The intent that opens the app's activity with `action`. The activity is the launcher, which
   * any app may start: the install's secret ([Actions.token]) says the intent is ours.
   */
  fun openAppIntent(context: Context, ring: String?, action: Bundle?): Intent {
    val launcher = context.packageManager.getLaunchIntentForPackage(context.packageName)
    // Not the launcher's own intent: a singleTask activity already running would only come to
    // the front for it, without onNewIntent.
    val intent = Intent(ACTION_OPEN)
      .setPackage(context.packageName)
      .setComponent(launcher?.component)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
      .putExtra(Actions.EXTRA_TOKEN, Actions.token(context))
    if (ring != null) intent.putExtra(Actions.EXTRA_RING, ring)
    if (action != null) intent.putExtra(Actions.EXTRA_ACTION, action)
    return intent
  }

  /** The broadcast that declines `call` (the notification's Decline, the ring screen's). */
  fun declineIntent(context: Context, call: RingingCall): Intent =
    Intent(context, NotificationActionReceiver::class.java)
      .setAction(NotificationActionReceiver.ACTION_DECLINE)
      .putExtra(Actions.EXTRA_ACTION, Actions.decline(call.account, call.roomId, call.callId))
      .putExtra(Actions.EXTRA_RING, call.id)

  /** One pending intent per notification and button: the same request code would share extras. */
  private fun requestCode(id: String, kind: String) = "$id|$kind".hashCode()

  /**
   * The status bar icon: expo-notifications' (its `icon` option), else an app drawable named
   * `notification_icon`, else the module's speech bubble.
   */
  private fun smallIcon(context: Context): Int {
    val metaData = try {
      context.packageManager.getApplicationInfo(context.packageName, PackageManager.GET_META_DATA).metaData
    } catch (_: PackageManager.NameNotFoundException) {
      null
    }
    val configured = metaData?.getInt("expo.modules.notifications.default_notification_icon", 0) ?: 0
    if (configured != 0) return configured
    val named = context.resources.getIdentifier("notification_icon", "drawable", context.packageName)
    return if (named != 0) named else R.drawable.bm_notification_icon
  }

  /** A person's picture from its file, as a square the system rounds; null without one. */
  private fun picture(path: String?): IconCompat? = pictureBitmap(path)?.let(IconCompat::createWithBitmap)

  /** A person's picture from its file, cut square and at most [PICTURE_SIZE]; null without one. */
  fun pictureBitmap(path: String?): Bitmap? {
    path ?: return null
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
    var sample = 1
    while (minOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= PICTURE_SIZE) sample *= 2
    val bitmap = BitmapFactory.decodeFile(path, BitmapFactory.Options().apply { inSampleSize = sample }) ?: return null
    val side = minOf(bitmap.width, bitmap.height)
    val square = Bitmap.createBitmap(bitmap, (bitmap.width - side) / 2, (bitmap.height - side) / 2, side, side)
    return if (side > PICTURE_SIZE) Bitmap.createScaledBitmap(square, PICTURE_SIZE, PICTURE_SIZE, true) else square
  }
}
