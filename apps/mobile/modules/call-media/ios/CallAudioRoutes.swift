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

  /// The routes there are now: `id`, `kind` ("phone", "speaker" or "headset") and the headset's
  /// name. An iPad has no earpiece.
  static func available() -> [[String: Any?]] {
    let session = AVAudioSession.sharedInstance()
    let inputs = (session.availableInputs ?? []).filter { headsets.contains($0.portType) }
    // Headphones without a microphone: the route's outputs no headset input goes with.
    let outputs = inputs.isEmpty ? session.currentRoute.outputs.filter { !builtIn.contains($0.portType) } : []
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
      try? session.overrideOutputAudioPort(.speaker)
      return
    }
    try? session.overrideOutputAudioPort(.none)
    let input = session.availableInputs?.first { id == "phone" ? $0.portType == .builtInMic : $0.uid == id }
    try? session.setPreferredInput(input)
  }
}
