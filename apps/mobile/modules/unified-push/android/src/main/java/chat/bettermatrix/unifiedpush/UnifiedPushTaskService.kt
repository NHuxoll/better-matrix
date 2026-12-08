package chat.bettermatrix.unifiedpush

import android.content.Intent
import com.facebook.react.HeadlessJsTaskService
import com.facebook.react.bridge.Arguments
import com.facebook.react.jstasks.HeadlessJsTaskConfig

/** Runs one push in JavaScript (`UNIFIED_PUSH_TASK` in modules/unified-push/index.ts). */
class UnifiedPushTaskService : HeadlessJsTaskService() {
  override fun getTaskConfig(intent: Intent?): HeadlessJsTaskConfig? {
    val message = intent?.getStringExtra(EXTRA_MESSAGE) ?: return null
    val data = Arguments.createMap().apply { putString("message", message) }
    // Allowed in front too: the running engine then decides (it notifies itself).
    return HeadlessJsTaskConfig(TASK, data, TIMEOUT_MS, true)
  }

  companion object {
    const val TASK = "BetterMatrixUnifiedPush"
    const val EXTRA_MESSAGE = "message"
    /** Reading a push without the engine opens the account's store: up to about 25 s. */
    private const val TIMEOUT_MS = 60_000L
  }
}
