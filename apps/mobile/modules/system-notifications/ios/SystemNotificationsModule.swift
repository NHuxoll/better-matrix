import ExpoModulesCore
import UIKit

/// The phone's own notification surfaces on iOS: see modules/system-notifications/index.ts.
/// Calls ring through CallKit (`CallRinger`); messages stay with expo-notifications and the
/// Notification Service Extension, so their functions do nothing here.
public class SystemNotificationsModule: Module {
  public func definition() -> ModuleDefinition {
    Name("SystemNotifications")

    Events("onAction")

    OnStartObserving("onAction") {
      ActionDelivery.shared.listen(self) { [weak self] action in
        self?.sendEvent("onAction", action)
      }
    }

    OnStopObserving("onAction") {
      ActionDelivery.shared.stopListening(self)
    }

    OnDestroy {
      ActionDelivery.shared.stopListening(self)
    }

    // CallKit's screen is worded by the system.
    Function("setLabels") { (_: [String: Any]) in }

    Function("showCall") { (call: RingingCallRecord) in
      guard let ring = call.ring else { return }
      DispatchQueue.main.async { CallRinger.shared.show(ring) }
    }

    Function("endCall") { (id: String) in
      DispatchQueue.main.async { CallRinger.shared.end(id) }
    }

    Function("showMessage") { (_: [String: Any]) in }

    Function("showReply") { (_: String, _: String) -> Bool in false }

    Function("clearConversation") { (_: String) in }

    Function("showsMessage") { (_: String, _: String) -> Bool in false }

    Function("beginBackgroundTask") { () -> Int in
      var task = UIBackgroundTaskIdentifier.invalid
      DispatchQueue.main.sync { task = ReplyTime.shared.take() }
      return task.rawValue
    }

    Function("endBackgroundTask") { (task: Int) in
      guard task != UIBackgroundTaskIdentifier.invalid.rawValue else { return }
      DispatchQueue.main.async {
        ReplyTime.shared.finish(UIBackgroundTaskIdentifier(rawValue: task))
      }
    }

    Function("takePendingActions") { () -> [[String: Any]] in
      ActionDelivery.shared.take()
    }

    Function("ringingOnCallScreen") { () -> Int in
      var ringing = 0
      DispatchQueue.main.sync { ringing = CallRinger.shared.ringing }
      return ringing
    }

    Function("startedWithoutScreen") { () -> Bool in
      var started = false
      DispatchQueue.main.sync { started = ScreenlessStart.started }
      return started
    }

    Function("canRingFullScreen") { () -> Bool in
      true
    }
  }
}

/// `RingingCall` in index.ts.
struct RingingCallRecord: Record {
  @Field var id: String = ""
  @Field var account: String = ""
  @Field var roomId: String = ""
  @Field var callerId: String = ""
  @Field var callerName: String = ""
  @Field var picture: String? = nil
  @Field var video: Bool = false
  @Field var untilMs: Double = 0
  @Field var callId: String? = nil
  /// Ignored: CallKit rings as the phone's own settings say.
  @Field var silent: Bool = false

  var ring: Ring? {
    guard !id.isEmpty else { return nil }
    return Ring(
      id: id,
      account: account,
      roomId: roomId,
      callerId: callerId,
      callerName: callerName,
      video: video,
      untilMs: untilMs,
      callId: callId
    )
  }
}

/// Hands `NotificationAction`s (index.ts) to JavaScript, each once: through the `onAction` event
/// while JavaScript listens, else queued for `takePendingActions`.
final class ActionDelivery {
  static let shared = ActionDelivery()

  private let lock = NSLock()
  private var pending: [[String: Any]] = []
  private weak var owner: AnyObject?
  private var listener: (([String: Any]) -> Void)?

  func listen(_ owner: AnyObject, _ listener: @escaping ([String: Any]) -> Void) {
    lock.lock()
    self.owner = owner
    self.listener = listener
    lock.unlock()
  }

  func stopListening(_ owner: AnyObject) {
    lock.lock()
    if self.owner === owner {
      self.owner = nil
      listener = nil
    }
    lock.unlock()
  }

  func deliver(_ action: [String: Any]) {
    lock.lock()
    let listener = owner == nil ? nil : self.listener
    if listener == nil { pending.append(action) }
    lock.unlock()
    guard let listener else {
      // No JavaScript listening: started without a screen, it takes the action when it boots.
      DispatchQueue.main.async { ScreenlessStart.start() }
      return
    }
    listener(action)
  }

  func take() -> [[String: Any]] {
    lock.lock()
    defer { lock.unlock() }
    let taken = pending
    pending = []
    return taken
  }
}
