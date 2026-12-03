import ExpoModulesCore
import ExpoNotifications
import PushKit
import UIKit
import UserNotifications

/// Lets a call ring while the app isn't running. Pushes reach the Notification Service Extension
/// (`apps/mobile/plugins/push/ios/NotificationService.swift`); one that turns out to be a ring is
/// handed to the app with `CXProvider.reportNewIncomingVoIPPushPayload`, which iOS delivers here
/// as a VoIP push, waking or launching the app. The registry exists from launch so iOS can
/// deliver it. The VoIP token is never sent anywhere: nothing pushes VoIP directly.
public class SystemNotificationsAppDelegate: ExpoAppDelegateSubscriber, PKPushRegistryDelegate {
  private var registry: PKPushRegistry?

  public func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
  ) -> Bool {
    let registry = PKPushRegistry(queue: .main)
    registry.delegate = self
    registry.desiredPushTypes = [.voIP]
    self.registry = registry
    // From launch, so a reply that launches the app is heard before iOS may suspend it.
    NotificationCenterManager.shared.addDelegate(ReplyTime.shared)
    return true
  }

  public func pushRegistry(_ registry: PKPushRegistry, didUpdate pushCredentials: PKPushCredentials, for type: PKPushType) {}

  /// Reports the ring to CallKit before `completion`, as iOS requires of every VoIP push.
  public func pushRegistry(
    _ registry: PKPushRegistry,
    didReceiveIncomingPushWith payload: PKPushPayload,
    for type: PKPushType,
    completion: @escaping () -> Void
  ) {
    guard type == .voIP else {
      completion()
      return
    }
    CallRinger.shared.showFromPush(payload.dictionaryPayload, completion: completion)
  }
}

/// Runs the app's JavaScript for a call or a reply that arrives while no screen is up. Under the
/// scene life cycle React Native starts only when a screen (scene) connects, and iOS launches the
/// app for a CallKit answer, a VoIP push or a notification's reply without one. The app delegate
/// hands over how to start it without a screen (`starter`, from plugins/withScreenlessStart.js);
/// JavaScript then boots the engine itself (`startedWithoutScreen`), and a screen connecting
/// later uses that same JavaScript. Main thread only.
public enum ScreenlessStart {
  /// Starts React Native without a screen; false when it was running already.
  public static var starter: (() -> Bool)?
  /// Whether JavaScript was started here, with no screen up.
  private(set) static var started = false

  static func start() {
    guard !started, UIApplication.shared.connectedScenes.isEmpty, let starter else { return }
    // Before starting: the bundle may load and ask before `starter` returns.
    started = true
    if !starter() { started = false }
  }
}

/// Background time for a reply typed into a notification: expo-notifications completes the
/// response at once, and iOS may suspend the app before its JavaScript sends the reply. Taken
/// when the reply arrives and handed to JavaScript (`beginBackgroundTask`), which ends it once
/// the reply is queued (`finish`); every task also ends on expiry or after `wait`, whichever
/// comes first, and only once. Main thread only.
final class ReplyTime: NotificationDelegate {
  static let shared = ReplyTime()

  private static let wait: TimeInterval = 25
  /// Tasks begun and not yet ended.
  private var open: Set<UIBackgroundTaskIdentifier> = []
  /// The task begun for the latest reply, until JavaScript takes it.
  private var waiting = UIBackgroundTaskIdentifier.invalid

  /// Hears every response; takes time for replies and leaves the response to expo-notifications.
  /// On the main thread, before expo-notifications completes it, whichever thread it came on.
  func didReceive(_ response: UNNotificationResponse, completionHandler: @escaping () -> Void) -> Bool {
    guard response is UNTextInputNotificationResponse else { return false }
    let hold = {
      if self.waiting == .invalid { self.waiting = self.begin() }
      ScreenlessStart.start()
    }
    if Thread.isMainThread { hold() } else { DispatchQueue.main.sync(execute: hold) }
    return false
  }

  /// The time taken for a reply, now JavaScript's to end; a new task when none is waiting.
  func take() -> UIBackgroundTaskIdentifier {
    let task = waiting
    waiting = .invalid
    return task != .invalid ? task : begin()
  }

  /// Ends `task`, once, whoever asks first.
  func finish(_ task: UIBackgroundTaskIdentifier) {
    guard open.remove(task) != nil else { return }
    if waiting == task { waiting = .invalid }
    UIApplication.shared.endBackgroundTask(task)
  }

  private func begin() -> UIBackgroundTaskIdentifier {
    var task = UIBackgroundTaskIdentifier.invalid
    task = UIApplication.shared.beginBackgroundTask(withName: "BetterMatrixReply") { [weak self] in
      self?.finish(task)
    }
    guard task != .invalid else { return task }
    open.insert(task)
    DispatchQueue.main.asyncAfter(deadline: .now() + Self.wait) { [weak self] in
      self?.finish(task)
    }
    return task
  }
}
