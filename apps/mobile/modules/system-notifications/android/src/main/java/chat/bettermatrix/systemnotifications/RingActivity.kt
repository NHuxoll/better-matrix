package chat.bettermatrix.systemnotifications

import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.graphics.Outline
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewOutlineProvider
import android.view.WindowManager
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import java.lang.ref.WeakReference

/**
 * The ring's own screen over the lock screen, which its full-screen intent opens: the caller,
 * Answer, Video (on a video call) and Decline, nothing of the app behind it. Answer and Video
 * ask to unlock, then open the app with the answer; Decline declines as the notification's
 * button does. It goes once the ring is answered, declined or over ([RingScreen.release]), or at its time.
 */
class RingActivity : Activity() {
  private val main = Handler(Looper.getMainLooper())
  private var call: RingingCall? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    if (!show(intent)) finish()
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    if (!show(intent)) finish()
  }

  override fun onDestroy() {
    main.removeCallbacksAndMessages(null)
    RingScreen.detach(this)
    super.onDestroy()
  }

  /** Shows the ring `intent` carries; false when it carries none, or it is over. */
  private fun show(intent: Intent?): Boolean {
    val ring = intent?.getBundleExtra(EXTRA_CALL)?.let(::callOf) ?: return false
    val left = ring.untilMs - System.currentTimeMillis()
    if (left <= 0) return false
    call = ring
    RingScreen.attach(this, ring.id)
    overLockScreen()
    main.removeCallbacksAndMessages(null)
    main.postDelayed({ finish() }, left)
    setContentView(layout(ring, Labels.load(this)))
    return true
  }

  private fun overLockScreen() {
    if (Build.VERSION.SDK_INT >= 27) {
      setShowWhenLocked(true)
      setTurnScreenOn(true)
    } else {
      @Suppress("DEPRECATION")
      window.addFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON)
    }
  }

  private fun answer(video: Boolean) {
    val ring = call ?: return
    val open = {
      Notifier.endCall(this, ring.id)
      startActivity(Notifier.openAppIntent(this, ring.id, Actions.answer(ring.account, ring.roomId, video)))
      finish()
    }
    val keyguard = getSystemService(KeyguardManager::class.java)
    // Unlocked already, there is nothing to dismiss (asking would fail): the app opens at once.
    if (!keyguard.isKeyguardLocked) return open()
    // The app opens only once the phone is unlocked: it shows the user's conversations.
    keyguard.requestDismissKeyguard(
      this,
      object : KeyguardManager.KeyguardDismissCallback() {
        override fun onDismissSucceeded() = open()
      },
    )
  }

  private fun decline() {
    val ring = call ?: return
    sendBroadcast(Notifier.declineIntent(this, ring))
    finish()
  }

  private fun layout(ring: RingingCall, labels: Labels): View {
    val column = LinearLayout(this).apply {
      orientation = LinearLayout.VERTICAL
      gravity = Gravity.CENTER
      setBackgroundColor(Color.rgb(0x1B, 0x1D, 0x22))
      setPadding(dp(24), dp(48), dp(24), dp(48))
    }
    Notifier.pictureBitmap(ring.picture)?.let { bitmap ->
      column.addView(
        ImageView(this).apply {
          setImageBitmap(bitmap)
          scaleType = ImageView.ScaleType.CENTER_CROP
          clipToOutline = true
          outlineProvider = object : ViewOutlineProvider() {
            override fun getOutline(view: View, outline: Outline) = outline.setOval(0, 0, view.width, view.height)
          }
        },
        LinearLayout.LayoutParams(dp(112), dp(112)).apply { bottomMargin = dp(24) },
      )
    }
    column.addView(text(ring.callerName.ifBlank { ring.callerId }, 28f, bold = true))
    column.addView(text(if (ring.video) labels.incomingVideoCall else labels.incomingCall, 16f, bold = false))
    val buttons = LinearLayout(this).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER
    }
    buttons.addView(button(labels.decline, Color.rgb(0xD9, 0x30, 0x25)) { decline() })
    if (ring.video) buttons.addView(button(labels.answerVideo, Color.rgb(0x3A, 0x6E, 0xD8)) { answer(true) })
    buttons.addView(button(labels.answer, Color.rgb(0x2E, 0x9E, 0x4F)) { answer(false) })
    column.addView(
      buttons,
      LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
        topMargin = dp(64)
      },
    )
    return column
  }

  private fun text(words: String, size: Float, bold: Boolean) = TextView(this).apply {
    text = words
    gravity = Gravity.CENTER
    setTextColor(Color.WHITE)
    setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
    if (bold) typeface = Typeface.DEFAULT_BOLD
  }

  private fun button(label: String, color: Int, onClick: () -> Unit) = Button(this).apply {
    text = label
    isAllCaps = false
    setTextColor(Color.WHITE)
    background = GradientDrawable().apply {
      setColor(color)
      cornerRadius = dp(28).toFloat()
    }
    setOnClickListener { onClick() }
    layoutParams = LinearLayout.LayoutParams(0, dp(56), 1f).apply {
      marginStart = dp(6)
      marginEnd = dp(6)
    }
  }

  private fun dp(value: Int) = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, value.toFloat(), resources.displayMetrics).toInt()

  companion object {
    private const val EXTRA_CALL = "chat.bettermatrix.notification.call"

    internal fun intent(context: Context, call: RingingCall): Intent =
      Intent(context, RingActivity::class.java)
        .putExtra(EXTRA_CALL, bundleOf(call))
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_USER_ACTION)

    private fun bundleOf(call: RingingCall) = Bundle().apply {
      putString("id", call.id)
      putString("account", call.account)
      putString("roomId", call.roomId)
      putString("callerId", call.callerId)
      putString("callerName", call.callerName)
      putString("picture", call.picture)
      putBoolean("video", call.video)
      putLong("untilMs", call.untilMs)
      putString("callId", call.callId)
      putBoolean("silent", call.silent)
    }

    private fun callOf(bundle: Bundle): RingingCall? {
      val id = bundle.getString("id") ?: return null
      val account = bundle.getString("account") ?: return null
      val roomId = bundle.getString("roomId") ?: return null
      return RingingCall(
        id = id,
        account = account,
        roomId = roomId,
        callerId = bundle.getString("callerId").orEmpty(),
        callerName = bundle.getString("callerName").orEmpty(),
        picture = bundle.getString("picture"),
        video = bundle.getBoolean("video"),
        untilMs = bundle.getLong("untilMs"),
        callId = bundle.getString("callId"),
        silent = bundle.getBoolean("silent"),
      )
    }
  }
}

/** The ring screen up, if any, and the ring it shows. Touched on the main thread only. */
internal object RingScreen {
  private val main = Handler(Looper.getMainLooper())
  private var screen: WeakReference<RingActivity>? = null
  private var ringing: String? = null

  fun attach(activity: RingActivity, ring: String) {
    screen = WeakReference(activity)
    ringing = ring
  }

  fun detach(activity: RingActivity) {
    if (screen?.get() === activity) {
      screen = null
      ringing = null
    }
  }

  /** Takes `ring`'s screen down: answered, declined or over. From any thread. */
  fun release(ring: String) {
    main.post {
      if (ringing != ring) return@post
      screen?.get()?.finish()
    }
  }
}
