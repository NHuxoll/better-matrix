import AVFoundation
import UIKit

/// Where a call plays on iOS: the phone's earpiece, the loudspeaker, or a connected headset
/// (Bluetooth, wired, USB, the car). A headset with a microphone is chosen as the session's
/// preferred input, which takes its output with it; the loudspeaker is an output override.
/// Headphones without one (wired, say) are only an output: while they are in, iOS plays there
/// rather than at the earpiece, so they take the earpiece's place.
enum CallAudioRoutes {
  private static let headsets: Set<AVAudioSession.Port> = [
    .bluetoothHFP, .headsetMic, .usbAudio, .carAudio, .bluetoothLE,
  ]

  private static let builtIn: Set<AVAudioSession.Port> = [.builtInSpeaker, .builtInReceiver]

  /// Headphones without a microphone that played before the loudspeaker was chosen: its override
  /// takes them out of the route, and clearing it plays there again. Read on the JavaScript
  /// thread, cleared on the main one: kept behind `lock`.
  private static var hidden: [AVAudioSessionPortDescription] = []
  private static let lock = NSLock()

  private static var underSpeaker: [AVAudioSessionPortDescription] {
    get { lock.withLock { hidden } }
    set { lock.withLock { hidden = newValue } }
  }

  /// The call's audio ended: headphones unplugged before the next call mustn't be offered then.
  static func forget() {
    underSpeaker = []
  }

  /// What plays now other than the phone itself.
  private static func playing(_ session: AVAudioSession) -> [AVAudioSessionPortDescription] {
    session.currentRoute.outputs.filter { !builtIn.contains($0.portType) }
  }

  /// The route changed: headphones that went are no longer under the loudspeaker.
  static func changed(_ notification: Notification) {
    let reason = notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
    if reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue { underSpeaker = [] }
  }

  /// The routes there are now: `id`, `kind` ("phone", "speaker" or "headset") and the headset's
  /// name. An iPad has no earpiece.
  static func available() -> [[String: Any?]] {
    let session = AVAudioSession.sharedInstance()
    let inputs = (session.availableInputs ?? []).filter { headsets.contains($0.portType) }
    // Headphones without a microphone: the route's outputs no headset input goes with, or those
    // the loudspeaker hides.
    let outputs = inputs.isEmpty ? (current() == "speaker" ? underSpeaker : playing(session)) : []
    var routes: [[String: Any?]] = []
    if UIDevice.current.userInterfaceIdiom == .phone && outputs.isEmpty {
      routes.append(["id": "phone", "kind": "phone", "name": nil])
    }
    routes.append(["id": "speaker", "kind": "speaker", "name": nil])
    for port in inputs + outputs {
      routes.append(["id": port.uid, "kind": "headset", "name": port.portName])
    }
    return routes
  }

  /// The route playing now, by its `id`.
  static func current() -> String? {
    let route = AVAudioSession.sharedInstance().currentRoute
    if route.outputs.contains(where: { $0.portType == .builtInSpeaker }) { return "speaker" }
    if route.outputs.contains(where: { $0.portType == .builtInReceiver }) { return "phone" }
    return route.inputs.first(where: { headsets.contains($0.portType) })?.uid
      ?? route.outputs.first(where: { !builtIn.contains($0.portType) })?.uid
  }

  static func choose(_ id: String) {
    let session = AVAudioSession.sharedInstance()
    if id == "speaker" {
      let headphones = playing(session)
      if !headphones.isEmpty { underSpeaker = headphones }
      try? session.overrideOutputAudioPort(.speaker)
      return
    }
    underSpeaker = []
    try? session.overrideOutputAudioPort(.none)
    let input = session.availableInputs?.first { id == "phone" ? $0.portType == .builtInMic : $0.uid == id }
    try? session.setPreferredInput(input)
  }
}
