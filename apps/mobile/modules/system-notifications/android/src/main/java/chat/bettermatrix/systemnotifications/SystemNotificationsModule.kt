package chat.bettermatrix.systemnotifications

import android.content.Context
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import expo.modules.kotlin.records.Field
import expo.modules.kotlin.records.Record

/** The phone's own notification surfaces on Android: see modules/system-notifications/index.ts. */
class SystemNotificationsModule : Module() {
  private val context: Context
    get() = requireNotNull(appContext.reactContext) { "no React context" }.applicationContext

  private val emit: (Map<String, Any?>) -> Unit = { action -> sendEvent("onAction", action) }

  override fun definition() = ModuleDefinition {
    Name("SystemNotifications")

    Events("onAction")

    OnStartObserving("onAction") { ActionDelivery.listen(emit) }

    OnStopObserving("onAction") { ActionDelivery.stopListening(emit) }

    OnDestroy { ActionDelivery.stopListening(emit) }

    Function("setLabels") { labels: ActionLabelsRecord ->
      Notifier.setLabels(context, labels.toLabels())
    }

    Function("showCall") { call: RingingCallRecord ->
      Notifier.showCall(context, call.toCall())
    }

    Function("endCall") { id: String ->
      Notifier.endCall(context, id)
    }

    Function("showMessage") { message: MessageNotificationRecord ->
      Notifier.showMessage(context, message.toMessage())
    }

    Function("showReply") { conversation: String, text: String ->
      Notifier.showReply(context, conversation, text)
    }

    Function("clearConversation") { conversation: String ->
      Notifier.clearConversation(context, conversation)
    }

    Function("showsMessage") { conversation: String, identifier: String ->
      Notifier.showsMessage(context, conversation, identifier)
    }

    Function("beginBackgroundTask") { 0 }

    Function("startedWithoutScreen") { false }

    // In front the app takes its rings back from the call screen (engine/notifications.ts).
    Function("ringingOnCallScreen") { 0 }

    Function("endBackgroundTask") { _: Int -> }

    Function("takePendingActions") {
      ActionDelivery.take()
    }

    Function("canRingFullScreen") {
      Notifier.canRingFullScreen(context)
    }
  }
}

class ActionLabelsRecord : Record {
  @Field val reply: String = ""
  @Field val replyInThread: String = ""
  @Field val placeholder: String = ""
  @Field val send: String = ""
  @Field val answer: String = ""
  @Field val answerVideo: String = ""
  @Field val decline: String = ""
  @Field val incomingCall: String = ""
  @Field val incomingVideoCall: String = ""
  @Field val you: String = ""
  @Field val callsChannel: String = ""
  @Field val silentCallsChannel: String = ""
  @Field val messagesChannel: String = ""

  internal fun toLabels(): Labels {
    val defaults = Labels()
    fun pick(value: String, default: String) = value.ifBlank { default }
    return Labels(
      reply = pick(reply, defaults.reply),
      replyInThread = pick(replyInThread, defaults.replyInThread),
      placeholder = pick(placeholder, defaults.placeholder),
      send = pick(send, defaults.send),
      answer = pick(answer, defaults.answer),
      answerVideo = pick(answerVideo, defaults.answerVideo),
      decline = pick(decline, defaults.decline),
      incomingCall = pick(incomingCall, defaults.incomingCall),
      incomingVideoCall = pick(incomingVideoCall, defaults.incomingVideoCall),
      you = pick(you, defaults.you),
      callsChannel = pick(callsChannel, defaults.callsChannel),
      silentCallsChannel = pick(silentCallsChannel, defaults.silentCallsChannel),
      messagesChannel = pick(messagesChannel, defaults.messagesChannel),
    )
  }
}

class RingingCallRecord : Record {
  @Field val id: String = ""
  @Field val account: String = ""
  @Field val roomId: String = ""
  @Field val callerId: String = ""
  @Field val callerName: String = ""
  @Field val picture: String? = null
  @Field val video: Boolean = false
  @Field val untilMs: Double = 0.0
  @Field val callId: String? = null
  @Field val silent: Boolean = false

  internal fun toCall() = RingingCall(
    id = id,
    account = account,
    roomId = roomId,
    callerId = callerId,
    callerName = callerName,
    picture = picture,
    video = video,
    untilMs = untilMs.toLong(),
    callId = callId,
    silent = silent,
  )
}

class MessageNotificationRecord : Record {
  @Field val identifier: String = ""
  @Field val conversation: String = ""
  @Field val account: String = ""
  @Field val roomId: String = ""
  @Field val eventId: String = ""
  @Field val threadRoot: String? = null
  @Field val group: String? = null
  @Field val senderId: String = ""
  @Field val senderName: String = ""
  @Field val body: String = ""
  @Field val picture: String? = null
  @Field val timestampMs: Double = 0.0
  @Field val quiet: Boolean = false

  internal fun toMessage() = MessageNotification(
    identifier = identifier,
    conversation = conversation,
    account = account,
    roomId = roomId,
    eventId = eventId,
    threadRoot = threadRoot,
    group = group,
    senderId = senderId,
    senderName = senderName,
    body = body,
    picture = picture,
    timestampMs = timestampMs.toLong(),
    quiet = quiet,
  )
}
