package chat.bettermatrix.callmedia

import android.content.Context
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import java.util.concurrent.Executors

/**
 * The phone's audio during a call: communication mode (the platform's echo cancellation and the
 * call volume), and where the call plays: the earpiece, the loudspeaker or a headset. libwebrtc's audio
 * device module plays and records; this only routes.
 */
class CallAudio(context: Context) {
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
   * name. Before Android 12 the platform routes headsets itself: only the earpiece and the
   * loudspeaker are offered.
   */
  fun routes(): List<Map<String, Any?>> {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
      return listOf(route(PHONE, "phone", null), route(SPEAKER, "speaker", null))
    }
    return manager.availableCommunicationDevices.mapNotNull { device ->
      when (device.type) {
        AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> route(PHONE, "phone", null)
        AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> route(SPEAKER, "speaker", null)
        in HEADSETS -> route(device.id.toString(), "headset", device.productName.toString())
        else -> null
      }
    }.distinctBy { it["id"] }
  }

  /** The route playing now, by its `id`. */
  fun current(): String? {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
      @Suppress("DEPRECATION")
      return if (manager.isSpeakerphoneOn) SPEAKER else PHONE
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
    manager.addOnCommunicationDeviceChangedListener(Executors.newSingleThreadExecutor(), chosen)
    return {
      manager.unregisterAudioDeviceCallback(devices)
      manager.removeOnCommunicationDeviceChangedListener(chosen)
    }
  }

  private fun route(id: String, kind: String, name: String?) = mapOf("id" to id, "kind" to kind, "name" to name)

  private companion object {
    const val PHONE = "phone"
    const val SPEAKER = "speaker"

    val HEADSETS = setOf(
      AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
      AudioDeviceInfo.TYPE_WIRED_HEADSET,
      AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
      AudioDeviceInfo.TYPE_USB_HEADSET,
      AudioDeviceInfo.TYPE_BLE_HEADSET,
    )
  }
}
