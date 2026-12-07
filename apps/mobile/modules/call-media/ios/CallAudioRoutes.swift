import AVFoundation
import UIKit

/// Where a call plays on iOS: the phone's earpiece, the loudspeaker, or a connected headset
/// (Bluetooth, wired, USB, the car). A headset is chosen as the session's preferred input, which
/// takes its output with it; the loudspeaker is an output override.
enum CallAudioRoutes {
  private static let headsets: Set<AVAudioSession.Port> = [
    .bluetoothHFP, .headsetMic, .usbAudio, .carAudio, .bluetoothLE,
  ]

  /// The routes there are now: `id`, `kind` ("phone", "speaker" or "headset") and the headset's
  /// name. An iPad has no earpiece.
  static func available() -> [[String: Any?]] {
    let session = AVAudioSession.sharedInstance()
    var routes: [[String: Any?]] = []
    if UIDevice.current.userInterfaceIdiom == .phone {
      routes.append(["id": "phone", "kind": "phone", "name": nil])
    }
    routes.append(["id": "speaker", "kind": "speaker", "name": nil])
    for port in session.availableInputs ?? [] where headsets.contains(port.portType) {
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
