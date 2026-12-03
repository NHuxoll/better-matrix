import AVFoundation
import CallKit
import CryptoKit
import Foundation
import UIKit

/// A ring as CallKit shows it: `RingingCall` in index.ts, or the payload the Notification Service
/// Extension hands over through PushKit (`apps/mobile/plugins/push/ios/NotificationService.swift`,
/// same keys).
struct Ring {
  /// `account|roomId`, stable per ring.
  let id: String
  let account: String
  let roomId: String
  let callerId: String
  let callerName: String
  let video: Bool
  /// When it stops ringing, in milliseconds since the epoch.
  let untilMs: Double
  /// A one-to-one invite's call ID; nil for a MatrixRTC ring.
  let callId: String?

  /// From a PushKit payload; nil when it doesn't name a ring.
  init?(payload: [AnyHashable: Any]) {
    guard
      let id = payload["id"] as? String, !id.isEmpty,
      let account = payload["account"] as? String,
      let roomId = payload["roomId"] as? String
    else { return nil }
    self.id = id
    self.account = account
    self.roomId = roomId
    callerId = payload["callerId"] as? String ?? ""
    callerName = payload["callerName"] as? String ?? ""
    video = (payload["video"] as? NSNumber)?.boolValue ?? false
    untilMs = (payload["untilMs"] as? NSNumber)?.doubleValue ?? 0
    callId = payload["callId"] as? String
  }

  init(
    id: String,
    account: String,
    roomId: String,
    callerId: String,
    callerName: String,
    video: Bool,
    untilMs: Double,
    callId: String?
  ) {
    self.id = id
    self.account = account
    self.roomId = roomId
    self.callerId = callerId
    self.callerName = callerName
    self.video = video
    self.untilMs = untilMs
    self.callId = callId
  }

  /// Seconds until it stops ringing.
  var secondsLeft: TimeInterval {
    untilMs / 1000 - Date().timeIntervalSince1970
  }

  /// CallKit's ID for it: derived from `id`, so a ring reported twice (from a push, then by the
  /// running engine) is one call.
  var uuid: UUID { Ring.uuid(for: id) }

  static func uuid(for id: String) -> UUID {
    var bytes = Array(SHA256.hash(data: Data(id.utf8)).prefix(16))
    bytes[6] = (bytes[6] & 0x0F) | 0x50 // version 5 (name-based)
    bytes[8] = (bytes[8] & 0x3F) | 0x80 // RFC 4122 variant
    return UUID(uuid: (
      bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
      bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    ))
  }
}

/// Rings with CallKit, and turns what the user does on its screen into `NotificationAction`s:
/// Answer → `answer`, End before answering → `decline`, End after → `hangUp`. Main thread only.
final class CallRinger: NSObject, CXProviderDelegate {
  static let shared = CallRinger()

  private struct Shown {
    let ring: Ring
    var answered = false
    var lapse: DispatchWorkItem?
  }

  private let provider: CXProvider
  /// The calls CallKit shows, by their UUID.
  private var shown: [UUID: Shown] = [:]
  /// Rings the user ended here (declined on CallKit's screen) or that lapsed, until they would
  /// have stopped ringing or the app saw them leave (`end`): reported again meanwhile (the
  /// engine hearing a ring the push already rang and the user declined), they stay down.
  private var over: [UUID: Double] = [:]

  override private init() {
    let configuration = CXProviderConfiguration()
    configuration.supportsVideo = true
    configuration.maximumCallGroups = 1
    configuration.maximumCallsPerCallGroup = 1
    configuration.includesCallsInRecents = false
    configuration.supportedHandleTypes = [.generic]
    provider = CXProvider(configuration: configuration)
    super.init()
    provider.setDelegate(self, queue: .main)
  }

  /// How many calls ring on CallKit's screen (not yet answered): its own ringtone plays for them.
  var ringing: Int { shown.values.filter { !$0.answered }.count }

  /// Rings `ring` until its time is up or `end`. A ring already shown, or already over, is left
  /// as it is.
  func show(_ ring: Ring) {
    guard ring.secondsLeft > 0 else { return }
    report(ring) {}
  }

  /// From PushKit: iOS requires a call reported to CallKit before `completion`, whatever the
  /// payload says, or it ends the app (and stops waking it). A ring that can't be shown is
  /// reported and ended at once.
  func showFromPush(_ payload: [AnyHashable: Any], completion: @escaping () -> Void) {
    // The engine, running from now on, hears the ring too, so an answer joins without a wait.
    defer { ScreenlessStart.start() }
    // In front the app's running engine hears the ring and rings with its own card (and chime):
    // CallKit only gets the call iOS insists on, ended at once.
    guard
      let ring = Ring(payload: payload), ring.secondsLeft > 0, !isOver(ring.uuid),
      UIApplication.shared.applicationState != .active
    else {
      reportEnded(completion: completion)
      return
    }
    guard shown[ring.uuid] == nil else {
      // Already ringing (the engine heard it first): reporting it again only fails with
      // `callUUIDAlreadyExists`, which is what iOS asks for.
      provider.reportNewIncomingCall(with: ring.uuid, update: CXCallUpdate()) { _ in
        DispatchQueue.main.async { completion() }
      }
      return
    }
    report(ring, completion: completion)
  }

  /// Takes `id`'s call down: answered elsewhere, declined in the app, lapsed, or its call ended.
  /// The app's word is final (its engine saw the ring leave): no memory of it is kept, so the
  /// next ring in the room (a redial) is a new call that rings.
  func end(_ id: String) {
    let uuid = Ring.uuid(for: id)
    over.removeValue(forKey: uuid)
    guard let call = shown.removeValue(forKey: uuid) else { return }
    call.lapse?.cancel()
    provider.reportCall(with: uuid, endedAt: nil, reason: .remoteEnded)
  }

  private func report(_ ring: Ring, completion: @escaping () -> Void) {
    let uuid = ring.uuid
    guard shown[uuid] == nil, !isOver(uuid) else {
      completion()
      return
    }
    shown[uuid] = Shown(ring: ring)
    let update = CXCallUpdate()
    update.remoteHandle = CXHandle(type: .generic, value: ring.callerId.isEmpty ? ring.roomId : ring.callerId)
    update.localizedCallerName = ring.callerName.isEmpty ? nil : ring.callerName
    update.hasVideo = ring.video
    update.supportsHolding = false
    update.supportsGrouping = false
    update.supportsUngrouping = false
    update.supportsDTMF = false
    provider.reportNewIncomingCall(with: uuid, update: update) { [weak self] error in
      DispatchQueue.main.async {
        defer { completion() }
        guard let self else { return }
        if error != nil {
          // Do Not Disturb, blocked, or too many calls: nothing rings.
          self.shown.removeValue(forKey: uuid)
          return
        }
        self.scheduleLapse(uuid, after: ring.secondsLeft)
      }
    }
  }

  /// A call iOS insists on seeing, ended straight away (under an ID of its own, so it never
  /// touches a real ring).
  private func reportEnded(completion: @escaping () -> Void) {
    let uuid = UUID()
    let update = CXCallUpdate()
    update.remoteHandle = CXHandle(type: .generic, value: "")
    provider.reportNewIncomingCall(with: uuid, update: update) { [weak self] _ in
      DispatchQueue.main.async {
        self?.provider.reportCall(with: uuid, endedAt: nil, reason: .failed)
        completion()
      }
    }
  }

  private func scheduleLapse(_ uuid: UUID, after seconds: TimeInterval) {
    let lapse = DispatchWorkItem { [weak self] in
      guard let self, let call = self.shown[uuid], !call.answered else { return }
      self.shown.removeValue(forKey: uuid)
      self.remember(call.ring)
      self.provider.reportCall(with: uuid, endedAt: nil, reason: .unanswered)
    }
    shown[uuid]?.lapse = lapse
    DispatchQueue.main.asyncAfter(deadline: .now() + max(seconds, 0), execute: lapse)
  }

  private func remember(_ ring: Ring) {
    let now = Date().timeIntervalSince1970 * 1000
    over = over.filter { $0.value > now }
    if ring.untilMs > now { over[ring.uuid] = ring.untilMs }
  }

  private func isOver(_ uuid: UUID) -> Bool {
    guard let until = over[uuid] else { return false }
    return until > Date().timeIntervalSince1970 * 1000
  }

  // MARK: CXProviderDelegate

  /// CallKit dropped every call: an answered one is hung up (or, still being answered,
  /// declined), so nothing stays connected without its screen.
  func providerDidReset(_ provider: CXProvider) {
    for call in shown.values {
      call.lapse?.cancel()
      if call.answered {
        ActionDelivery.shared.deliver([
          "type": "hangUp",
          "account": call.ring.account,
          "roomId": call.ring.roomId,
        ])
      }
    }
    shown = [:]
  }

  func provider(_ provider: CXProvider, perform action: CXAnswerCallAction) {
    guard var call = shown[action.callUUID] else {
      action.fail()
      return
    }
    call.answered = true
    call.lapse?.cancel()
    call.lapse = nil
    shown[action.callUUID] = call
    // The session's shape before CallKit activates it (`provider(_:didActivate:)`); the call's
    // own audio starts once JavaScript joins (`CallMedia.setAudioActive`).
    let session = AVAudioSession.sharedInstance()
    try? session.setCategory(.playAndRecord, mode: .voiceChat, options: [.allowBluetooth, .allowBluetoothA2DP])
    ActionDelivery.shared.deliver([
      "type": "answer",
      "account": call.ring.account,
      "roomId": call.ring.roomId,
      "video": call.ring.video,
    ])
    action.fulfill()
  }

  func provider(_ provider: CXProvider, perform action: CXEndCallAction) {
    guard let call = shown.removeValue(forKey: action.callUUID) else {
      action.fulfill()
      return
    }
    call.lapse?.cancel()
    remember(call.ring)
    if call.answered {
      ActionDelivery.shared.deliver([
        "type": "hangUp",
        "account": call.ring.account,
        "roomId": call.ring.roomId,
      ])
    } else {
      ActionDelivery.shared.deliver([
        "type": "decline",
        "account": call.ring.account,
        "roomId": call.ring.roomId,
        "callId": call.ring.callId ?? NSNull(),
      ])
    }
    action.fulfill()
  }

  /// Muting and holding from CallKit's screen aren't wired to the call: the button springs back.
  func provider(_ provider: CXProvider, perform action: CXSetMutedCallAction) {
    action.fail()
  }

  func provider(_ provider: CXProvider, perform action: CXSetHeldCallAction) {
    action.fail()
  }

  func provider(_ provider: CXProvider, didActivate audioSession: AVAudioSession) {
    WebRTCAudioSession.didActivate(audioSession)
  }

  func provider(_ provider: CXProvider, didDeactivate audioSession: AVAudioSession) {
    WebRTCAudioSession.didDeactivate(audioSession)
  }
}

/// Tells libwebrtc's audio session (linked into the app with the engine) that CallKit activated
/// or deactivated the system's, so its audio unit starts and stops with it. Looked up at run
/// time: the module has no WebRTC headers, and LiveKit's build may prefix the class. Nothing
/// happens when neither class is there.
enum WebRTCAudioSession {
  static func didActivate(_ session: AVAudioSession) {
    call("audioSessionDidActivate:", session)
  }

  static func didDeactivate(_ session: AVAudioSession) {
    call("audioSessionDidDeactivate:", session)
  }

  private static func call(_ name: String, _ session: AVAudioSession) {
    let sharedInstance = NSSelectorFromString("sharedInstance")
    let selector = NSSelectorFromString(name)
    for className in ["RTCAudioSession", "LKRTCAudioSession"] {
      guard
        let type = NSClassFromString(className) as AnyObject?,
        type.responds(to: sharedInstance),
        let shared = type.perform(sharedInstance)?.takeUnretainedValue() as? NSObject,
        shared.responds(to: selector)
      else { continue }
      shared.perform(selector, with: session)
      return
    }
  }
}
