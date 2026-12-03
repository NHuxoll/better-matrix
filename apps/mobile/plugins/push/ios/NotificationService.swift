// The Notification Service Extension (ADR 0010): a push names only an account, a room and an
// event (`event_id_only`), with a generic text. Before iOS shows it, this asks the engine's
// library (bm_push_fetch, packages/matrix-ffi/src/push.rs) to open the account's store in the
// App Group container, fetch and decrypt the event, and word the notification; it shows the
// generic text when that fails or time runs out. While the app is in front the library leaves
// the push alone, and the app keeps it from showing (its own sync notifies).
//
// A message from someone shows as a communication notification, with their picture (Intents),
// and offers Reply (its category, registered by the app). A ring is handed to the app, which
// rings with CallKit (modules/system-notifications: PushKit wakes it), and still shows.
//
// Copied into ios/BetterMatrixPush by plugins/withPush.js; never edit the copy.

import CallKit
import Foundation
import Intents
import Security
import UserNotifications

final class NotificationService: UNNotificationServiceExtension {
  private var contentHandler: ((UNNotificationContent) -> Void)?
  private var fallback: UNNotificationContent?
  private let lock = NSLock()
  private var delivered = false

  override func didReceive(
    _ request: UNNotificationRequest,
    withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
  ) {
    self.contentHandler = contentHandler
    // The push's own generic text, marked so the app's full notification of its event, once
    // read, replaces it without alerting again (`alreadyUp` in notificationRules.ts).
    let generic = Self.provisional(request.content)
    fallback = generic
    guard
      let content = request.content.mutableCopy() as? UNMutableNotificationContent,
      let dataDir = PushEnvironment.dataDirectory,
      let userInfo = request.content.userInfo as? [String: Any],
      JSONSerialization.isValidJSONObject(userInfo),
      let payload = try? JSONSerialization.data(withJSONObject: userInfo),
      let json = String(data: payload, encoding: .utf8)
    else {
      deliver(generic)
      return
    }
    DispatchQueue.global(qos: .userInitiated).async {
      guard let shown = PushBridge.fetch(payload: json, dataDir: dataDir) else {
        self.deliver(generic)
        return
      }
      // Read, but not its event (no key yet): generic too, and replaced the same way.
      if shown.provisional == true { Self.addData(content, key: "provisional", value: "1") }
      content.title = shown.title
      content.body = shown.body
      content.threadIdentifier = shown.thread
      if let category = shown.category, !category.isEmpty { content.categoryIdentifier = category }
      if let threadRoot = shown.threadRoot { Self.addData(content, key: "thread_root", value: threadRoot) }
      guard let call = shown.call else {
        self.deliver(Communication.content(content, shown: shown))
        return
      }
      // Not a message: a call donates no message to Siri (CallKit reports the call itself).
      let finished: UNNotificationContent = content
      Ringing.handOver(call, picture: shown.sender?.picture) { handedOver in
        // CallKit rings; the notification stays for the record, quietly: no sound, and no
        // banner beside the call screen (passive, straight to the Notification Center).
        if handedOver, let quiet = finished.mutableCopy() as? UNMutableNotificationContent {
          quiet.sound = nil
          quiet.interruptionLevel = .passive
          self.deliver(quiet)
        } else {
          self.deliver(finished)
        }
      }
    }
  }

  /// `content` marked `provisional` in its data.
  private static func provisional(_ content: UNNotificationContent) -> UNNotificationContent {
    guard let marked = content.mutableCopy() as? UNMutableNotificationContent else { return content }
    addData(marked, key: "provisional", value: "1")
    return marked
  }

  /// Adds `key` to the notification's data: expo-notifications reads a push's data from
  /// `userInfo["body"]` (where Expo's push service nests the gateway's), else from `userInfo`.
  private static func addData(_ content: UNMutableNotificationContent, key: String, value: String) {
    var userInfo = content.userInfo
    if var body = userInfo["body"] as? [String: Any] {
      body[key] = value
      userInfo["body"] = body
    } else {
      userInfo[key] = value
    }
    content.userInfo = userInfo
  }

  override func serviceExtensionTimeWillExpire() {
    if let fallback { deliver(fallback) }
  }

  /// Hands iOS the notification, once.
  private func deliver(_ content: UNNotificationContent) {
    lock.lock()
    let first = !delivered
    delivered = true
    lock.unlock()
    if first { contentHandler?(content) }
  }
}

/// What the extension shares with the app, from its Info.plist (written by the config plugin).
enum PushEnvironment {
  /// The engine's data directory in the App Group container: `<container>/matrix`.
  static var dataDirectory: String? {
    guard
      let group = Bundle.main.object(forInfoDictionaryKey: "BMAppGroup") as? String,
      let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
    else { return nil }
    return container.appendingPathComponent("matrix", isDirectory: true).path
  }

  /// The keychain access group the app's secrets live in (`<team>.chat.bettermatrix.mobile`).
  static var keychainGroup: String? {
    Bundle.main.object(forInfoDictionaryKey: "BMKeychainGroup") as? String
  }
}

/// What the library said to show (`matrix_ffi::push::Shown`; snake_case keys).
struct Shown: Decodable {
  let title: String
  let body: String
  let thread: String
  /// The category whose actions it offers; empty or missing for none.
  let category: String?
  /// The thread the message is in, for a reply from the notification to join it.
  let threadRoot: String?
  /// Who sent it: shown as a communication notification with their picture.
  let sender: ShownSender?
  /// The conversation's name in a group; nil in a one-to-one chat.
  let group: String?
  /// The text without the sender's name before it, for a communication notification (which
  /// names the sender itself).
  let senderBody: String?
  /// A call that rings: handed to the app for CallKit.
  let call: PushCall?
  /// The generic text for an event the library couldn't read.
  let provisional: Bool?
}

/// `matrix_ffi::push::ShownSender`.
struct ShownSender: Decodable {
  let id: String
  let name: String
  /// Their picture, copied to a file in the App Group container.
  let picture: String?
}

/// `matrix_core::PushCall` (the caller's avatar isn't needed: `ShownSender.picture` has it).
struct PushCall: Decodable {
  struct Caller: Decodable {
    let id: String
    let name: String
  }

  let account: String
  let roomId: String
  let roomName: String
  let eventId: String
  let caller: Caller
  let video: Bool
  let untilMs: Double
  let callId: String?
}

/// The library's answer (`matrix_ffi::push::NativePush`).
private struct NativePush: Decodable {
  let shown: Shown?
}

/// A message from someone as a communication notification: their name and picture, the
/// conversation (and its name in a group) as Messages shows them.
enum Communication {
  /// `content` updated from a donated incoming `INSendMessageIntent`; `content` itself when
  /// there is no sender or the update fails (no entitlement, say).
  static func content(_ content: UNMutableNotificationContent, shown: Shown) -> UNNotificationContent {
    guard let sender = shown.sender else { return content }
    // The system names the sender itself; the plain content keeps "Grace: …" in case the
    // update fails.
    let communication = (content.mutableCopy() as? UNMutableNotificationContent) ?? content
    if let senderBody = shown.senderBody { communication.body = senderBody }
    let image = sender.picture
      .flatMap { try? Data(contentsOf: URL(fileURLWithPath: $0)) }
      .map { INImage(imageData: $0) }
    let from = INPerson(
      personHandle: INPersonHandle(value: sender.id, type: .unknown),
      nameComponents: nil,
      displayName: sender.name,
      image: image,
      contactIdentifier: nil,
      customIdentifier: sender.id
    )
    // The account the push is for: `thread` is `account|room`.
    let account = shown.thread.split(separator: "|", maxSplits: 1).first.map(String.init)
    let me = INPerson(
      personHandle: INPersonHandle(value: account, type: .unknown),
      nameComponents: nil,
      displayName: nil,
      image: nil,
      contactIdentifier: nil,
      customIdentifier: account,
      isMe: true
    )
    // More than one recipient makes it a group, titled with its name.
    let intent = INSendMessageIntent(
      recipients: shown.group == nil ? [me] : [me, from],
      outgoingMessageType: .outgoingMessageText,
      content: communication.body,
      speakableGroupName: shown.group.map { INSpeakableString(spokenPhrase: $0) },
      conversationIdentifier: shown.thread,
      serviceName: nil,
      sender: from,
      attachments: nil
    )
    if let image { intent.setImage(image, forParameterNamed: \.sender) }
    let interaction = INInteraction(intent: intent, response: nil)
    interaction.direction = .incoming
    interaction.donate(completion: nil)
    return (try? communication.updating(from: intent)) ?? content
  }
}

/// Hands a ring to the app, which rings with CallKit: iOS wakes or launches it through PushKit
/// (modules/system-notifications, `SystemNotificationsAppDelegate`) with this payload.
enum Ringing {
  static func handOver(_ call: PushCall, picture: String?, done: @escaping (Bool) -> Void) {
    var payload: [AnyHashable: Any] = [
      "id": "\(call.account)|\(call.roomId)",
      "account": call.account,
      "roomId": call.roomId,
      "callerId": call.caller.id,
      "callerName": call.caller.name,
      "video": call.video,
      "untilMs": call.untilMs,
    ]
    if let callId = call.callId { payload["callId"] = callId }
    if let picture { payload["picture"] = picture }
    CXProvider.reportNewIncomingVoIPPushPayload(payload) { error in done(error == nil) }
  }
}

/// Calls the engine's library.
enum PushBridge {
  /// The notification to show for `payload`, or nil to keep the push's own text.
  static func fetch(payload: String, dataDir: String) -> Shown? {
    let secrets = BmSecrets(
      context: nil,
      get: { _, key, value in
        guard let key, let value else { return false }
        switch Keychain.get(String(cString: key)) {
        case .failed: return false
        case .missing:
          value.pointee = nil
          return true
        case .found(let text):
          value.pointee = strdup(text)
          return true
        }
      },
      set: { _, key, value in
        guard let key, let value else { return false }
        return Keychain.set(String(cString: key), String(cString: value))
      },
      delete: { _, key in
        guard let key else { return false }
        return Keychain.delete(String(cString: key))
      }
    )
    guard let answer = bm_push_fetch(payload, dataDir, secrets) else { return nil }
    defer { bm_push_free(answer) }
    let data = Data(String(cString: answer).utf8)
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return (try? decoder.decode(NativePush.self, from: data))?.shown
  }
}

/// The app's secrets as expo-secure-store keeps them (apps/mobile/src/engine/secrets.ts): generic
/// passwords under the service `chat.bettermatrix.mobile:no-auth`, the (already escaped) key as
/// account and generic attribute, readable after the first unlock, in the shared access group.
enum Keychain {
  enum Read {
    case found(String)
    case missing
    case failed
  }

  private static let service = "chat.bettermatrix.mobile"

  private static func query(_ key: String, service: String) -> [String: Any] {
    let encoded = Data(key.utf8)
    var query: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: service,
      kSecAttrGeneric as String: encoded,
      kSecAttrAccount as String: encoded,
    ]
    if let group = PushEnvironment.keychainGroup { query[kSecAttrAccessGroup as String] = group }
    return query
  }

  static func get(_ key: String) -> Read {
    // expo-secure-store reads its current name first, then the one older versions wrote.
    for name in ["\(service):no-auth", service] {
      var search = query(key, service: name)
      search[kSecMatchLimit as String] = kSecMatchLimitOne
      search[kSecReturnData as String] = kCFBooleanTrue
      var item: CFTypeRef?
      let status = SecItemCopyMatching(search as CFDictionary, &item)
      switch status {
      case errSecSuccess:
        guard let data = item as? Data, let text = String(data: data, encoding: .utf8) else { return .failed }
        return .found(text)
      case errSecItemNotFound:
        continue
      default:
        return .failed
      }
    }
    return .missing
  }

  static func set(_ key: String, _ value: String) -> Bool {
    let name = "\(service):no-auth"
    var add = query(key, service: name)
    add[kSecValueData as String] = Data(value.utf8)
    add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    let status = SecItemAdd(add as CFDictionary, nil)
    if status == errSecSuccess { return true }
    guard status == errSecDuplicateItem else { return false }
    let update: [String: Any] = [
      kSecValueData as String: Data(value.utf8),
      kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
    ]
    return SecItemUpdate(query(key, service: name) as CFDictionary, update as CFDictionary) == errSecSuccess
  }

  static func delete(_ key: String) -> Bool {
    var ok = true
    for name in ["\(service):no-auth", service] {
      let status = SecItemDelete(query(key, service: name) as CFDictionary)
      if status != errSecSuccess && status != errSecItemNotFound { ok = false }
    }
    return ok
  }
}
