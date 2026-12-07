package chat.bettermatrix.callmedia

import android.content.Context
import expo.modules.kotlin.exception.CodedException
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition

class CameraException(message: String) : CodedException(message)

/** Calls' native side on Android: see modules/call-media/index.ts. */
class CallMediaModule : Module() {
  private val context: Context
    get() = appContext.reactContext?.applicationContext ?: throw CameraException("no context")

  private val camera by lazy { CallCamera(context) }
  private val audio by lazy { CallAudio(context) }
  private var stopWatching: (() -> Unit)? = null

  private fun stopObserving() {
    stopWatching?.invoke()
    stopWatching = null
  }

  override fun definition() = ModuleDefinition {
    Name("CallMedia")

    // A headset connecting or going, or the route chosen: the stage's audio button follows.
    Events("onAudioRoute")

    OnStartObserving {
      stopWatching = audio.watch { sendEvent("onAudioRoute", emptyMap<String, Any?>()) }
    }

    OnStopObserving {
      stopObserving()
    }

    OnCreate {
      appContext.reactContext?.applicationContext?.let { CallMediaNative.initialize(it) }
    }

    OnDestroy {
      camera.stop()
      stopObserving()
    }

    Function("prepare") {
      CallMediaNative.initialize(context)
    }

    Function("cameras") {
      camera.names()
    }

    Function("startCamera") { device: String? ->
      camera.start(device)
    }

    Function("stopCamera") {
      camera.stop()
    }

    Function("setAudioActive") { active: Boolean ->
      audio.setActive(active)
    }

    Function("audioRoutes") {
      audio.routes()
    }

    Function("audioRoute") {
      audio.current()
    }

    Function("setAudioRoute") { id: String ->
      audio.choose(id)
    }

    View(CallVideoView::class) {
      Prop("video") { view: CallVideoView, video: Long ->
        view.setVideo(video)
      }
      Prop("contain") { view: CallVideoView, contain: Boolean? ->
        view.setContain(contain ?: false)
      }
      Prop("mirror") { view: CallVideoView, mirror: Boolean? ->
        view.setMirror(mirror ?: false)
      }
    }
  }
}
