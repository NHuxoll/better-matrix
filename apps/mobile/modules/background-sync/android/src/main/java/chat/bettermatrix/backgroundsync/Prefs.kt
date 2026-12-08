package chat.bettermatrix.backgroundsync

import android.content.Context

/** What the service needs without JavaScript: whether it ran, and its notification's words. */
internal object Prefs {
  private const val FILE = "background_sync"

  private fun prefs(context: Context) = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)

  fun running(context: Context) = prefs(context).getBoolean("running", false)

  fun setRunning(context: Context, running: Boolean) = prefs(context).edit().putBoolean("running", running).apply()

  fun title(context: Context) = prefs(context).getString("title", null) ?: "Better Matrix"

  fun text(context: Context) = prefs(context).getString("text", null) ?: "Receiving messages"

  fun channel(context: Context) = prefs(context).getString("channel", null) ?: "Background sync"

  fun setLabels(context: Context, title: String, text: String, channel: String) =
    prefs(context).edit().putString("title", title).putString("text", text).putString("channel", channel).apply()
}
