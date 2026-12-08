package chat.bettermatrix.unifiedpush

import android.content.Context
import expo.modules.kotlin.Promise
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import org.unifiedpush.android.connector.UnifiedPush

/** UnifiedPush for JavaScript: see modules/unified-push/index.ts. */
class UnifiedPushModule : Module() {
  private val context: Context
    get() = requireNotNull(appContext.reactContext) { "no React context" }.applicationContext

  override fun definition() = ModuleDefinition {
    Name("UnifiedPush")

    Events("onEndpoint")

    OnStartObserving("onEndpoint") {
      Endpoint.listener = { url -> sendEvent("onEndpoint", mapOf("endpoint" to url)) }
    }

    OnStopObserving("onEndpoint") { Endpoint.listener = null }

    OnDestroy { Endpoint.listener = null }

    Function("distributors") { UnifiedPush.getDistributors(context) }

    Function("savedDistributor") { UnifiedPush.getSavedDistributor(context) }

    Function("endpoint") { Endpoint.get(context) }

    /**
     * Registers with the distributor in use, else the user's default one (Android may ask which,
     * when several are installed). Resolves false when there is none.
     */
    AsyncFunction("register") { label: String, promise: Promise ->
      val activity = appContext.currentActivity
      val done = { ok: Boolean ->
        if (ok) UnifiedPush.register(context, messageForDistributor = label)
        promise.resolve(ok)
      }
      if (UnifiedPush.getSavedDistributor(context) != null) {
        done(true)
      } else if (activity != null) {
        UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { ok -> done(ok) }
      } else {
        val first = UnifiedPush.getDistributors(context).firstOrNull()
        if (first != null) UnifiedPush.saveDistributor(context, first)
        done(first != null)
      }
    }

    /** Uses `distributor` (a package from `distributors`) from now on. */
    Function("useDistributor") { distributor: String, label: String ->
      UnifiedPush.saveDistributor(context, distributor)
      UnifiedPush.register(context, messageForDistributor = label)
    }

    Function("unregister") {
      UnifiedPush.unregister(context)
      Endpoint.set(context, null)
    }
  }
}
