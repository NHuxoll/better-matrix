package chat.bettermatrix.callmedia

import android.content.Context
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper

/**
 * The phone's audio during a call: communication mode (the platform's echo cancellation and the
 * call volume), and where the call plays: the earpiece, the loudspeaker or a headset. libwebrtc's audio
 * device module plays and records; this only routes.
 */
class CallAudio(private val context: Context) {
  private val manager = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
  private var active = false

  fun setActive(on: Boolean) {
    if (on == active) return
    active = on
    if (on) {
      manager.mode = AudioManager.MODE_IN_COMMUNICATION
    } else {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        manager.clearCommunicationDevice()
      } else {
        @Suppress("DEPRECATION")
        manager.isSpeakerphoneOn = false
      }
      manager.mode = AudioManager.MODE_NORMAL
    }
  }

  /**
   * The routes there are now: `id`, `kind` ("phone", "speaker" or "headset") and the headset's
   * name. Every device the platform offers for calls is one (a hearing aid too), so the one
   * playing is always among them. Before Android 12 the platform routes a wired headset itself,
   * in the earpiece's place: it is offered with the loudspeaker, else the earpiece is.
   */
  fun routes(): List<Map<String, Any?>> {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
      val wired = wiredHeadset()
      val first = if (wired != null) route(WIRED, "headset", wired.productName.toString()) else route(PHONE, "phone", null)
      return listOf(first, route(SPEAKER, "speaker", null))
    }
    return manager.availableCommunicationDevices.map { device ->
      when (device.type) {
        AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> route(PHONE, "phone", null)
        AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> route(SPEAKER, "speaker", null)
        else -> route(device.id.toString(), "headset", device.productName.toString())
      }
    }.distinctBy { it["id"] }
  }

  /** The route playing now, by its `id`. */
  fun current(): String? {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
      @Suppress("DEPRECATION")
      return if (manager.isSpeakerphoneOn) SPEAKER else if (wiredHeadset() != null) WIRED else PHONE
    }
    val device = manager.communicationDevice ?: return null
    return when (device.type) {
      AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> PHONE
      AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> SPEAKER
      else -> device.id.toString()
    }
  }

  fun choose(id: String) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
      @Suppress("DEPRECATION")
      manager.isSpeakerphoneOn = id == SPEAKER
      return
    }
    val device = manager.availableCommunicationDevices.firstOrNull {
      when (id) {
        PHONE -> it.type == AudioDeviceInfo.TYPE_BUILTIN_EARPIECE
        SPEAKER -> it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER
        else -> it.id.toString() == id
      }
    }
    if (device != null) manager.setCommunicationDevice(device) else manager.clearCommunicationDevice()
  }

  /** Calls `changed` whenever a route comes, goes or is chosen, until the returned stop runs. */
  fun watch(changed: () -> Unit): () -> Unit {
    val devices = object : AudioDeviceCallback() {
      override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) = changed()

      override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) = changed()
    }
    manager.registerAudioDeviceCallback(devices, Handler(Looper.getMainLooper()))
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
      return { manager.unregisterAudioDeviceCallback(devices) }
    }
    val chosen = AudioManager.OnCommunicationDeviceChangedListener { changed() }
    manager.addOnCommunicationDeviceChangedListener(context.mainExecutor, chosen)
    return {
      manager.unregisterAudioDeviceCallback(devices)
      manager.removeOnCommunicationDeviceChangedListener(chosen)
    }
  }

  /** A wired headset (or USB one) plugged in, which the platform plays a call on by itself. */
  private fun wiredHeadset(): AudioDeviceInfo? =
    manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS).firstOrNull { it.type in WIRED_TYPES }

  private fun route(id: String, kind: String, name: String?) = mapOf("id" to id, "kind" to kind, "name" to name)

  private companion object {
    const val PHONE = "phone"
    const val SPEAKER = "speaker"
    const val WIRED = "wired"

    val WIRED_TYPES = setOf(
      AudioDeviceInfo.TYPE_WIRED_HEADSET,
      AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
      AudioDeviceInfo.TYPE_USB_HEADSET,
    )
  }
}
