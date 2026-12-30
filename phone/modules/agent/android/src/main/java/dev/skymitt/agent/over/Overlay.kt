package dev.skymitt.agent.over

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import android.view.WindowManager.LayoutParams
import android.view.animation.DecelerateInterpolator
import android.widget.LinearLayout
import android.widget.TextView
import dev.skymitt.agent.R
import dev.skymitt.agent.core.Box
import dev.skymitt.agent.core.Shows
import dev.skymitt.agent.core.Touch
import dev.skymitt.agent.loop.Hub
import dev.skymitt.agent.loop.State
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.roundToInt

/**
 * What we show over other apps: the cloud with the live words, the dart that
 * does the tapping, and the question before deleting. The accessibility access
 * allows it, so no other permission is needed.
 */
internal class Overlay(private val context: Context, onCloud: () -> Unit, onButton: () -> Unit) : Shows {
  private val windows = context.getSystemService(WindowManager::class.java)
  private val main = Handler(Looper.getMainLooper())
  private val density = context.resources.displayMetrics.density

  private val bar = Bar(context, windows, onCloud, onButton)
  private val stage = Stage(context)
  private var card: View? = null
  private var isShown = false
  @Volatile private var question: CompletableDeferred<Boolean>? = null
  private val onState: (State) -> Unit = { main.post { if (isShown) bar.update(Hub.state) } }

  fun show() = main.post {
    if (isShown) return@post
    isShown = true
    windows.addView(stage, overlayLayout(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT, isTouchable = false))
    val bars = WindowInsets.Type.statusBars() or WindowInsets.Type.displayCutout()
    bar.begin(maxOf(windows.currentWindowMetrics.windowInsets.getInsetsIgnoringVisibility(bars).top, dp(24)))
    Hub.listen(onState)
  }.let {}

  fun hide() = main.post {
    if (!isShown) return@post
    isShown = false
    Hub.forget(onState)
    removeCard()
    bar.end()
    stage.clear()
    windows.removeView(stage)
  }.let {}

  // ---- What the hands do

  /** The agent does not wait for the dart, only until our own cloud is out of the way. */
  override suspend fun touch(touch: Touch) = withContext(Dispatchers.Main) {
    stage.show(touch, bar.center)
    if (bar.covers(touch.x, touch.y) || bar.covers(touch.toX, touch.toY)) {
      bar.moveAwayFrom(touch.y)
      // Until the window is really there.
      delay(50)
    }
  }

  override suspend fun write(box: Box) = withContext(Dispatchers.Main) {
    stage.frame(box, bar.center, isBrief = true)
  }

  /** Runs this while nothing of ours is on the screen, such as for a picture of it. */
  suspend fun <T> hidden(action: suspend () -> T): T {
    suspend fun set(visibility: Int) = withContext(Dispatchers.Main + NonCancellable) {
      bar.view.visibility = visibility
      stage.alpha = if (visibility == View.VISIBLE) 1f else 0f
    }
    set(View.INVISIBLE)
    try {
      // Until Android has drawn it.
      delay(60)
      return action()
    } finally {
      set(View.VISIBLE)
    }
  }

  // ---- What the user should do or decide

  /** Points at something for the user to do. */
  suspend fun point(box: Box, words: String) = withContext(Dispatchers.Main) {
    if (bar.covers(box.centerX, box.centerY)) bar.moveAwayFrom(box.centerY)
    stage.frame(box, bar.center, isBrief = false)
    val height = windows.currentWindowMetrics.bounds.height()
    val isAbove = box.centerY > height / 2
    putCard(
      cardBox().apply { addView(words(words, 17f)) },
      isLow = isAbove,
      room = (if (isAbove) height - box.top else box.bottom) + dp(18),
      isTouchable = false,
    )
  }

  suspend fun clear() = withContext(Dispatchers.Main + NonCancellable) {
    stage.clear()
    removeCard()
  }

  fun tell(words: String) {
    main.post {
      if (!isShown) return@post
      putCard(cardBox().apply { addView(words(words, 16.5f)) }, isLow = true, room = dp(CARD_ROOM), isTouchable = false)
      val shown = card
      main.postDelayed({ if (card === shown) removeCard() }, TELL)
    }
  }

  /** Only a tap on "Yes" is a yes. No answer is a no. */
  suspend fun ask(about: String, limit: Long): Boolean {
    val answer = CompletableDeferred<Boolean>()
    question = answer
    try {
      withContext(Dispatchers.Main) { showQuestion(about, answer) }
      return withTimeoutOrNull(limit) { answer.await() } ?: false
    } finally {
      question = null
      clear()
    }
  }

  /** From any thread. */
  fun answer(isYes: Boolean) {
    question?.complete(isYes)
  }

  private fun showQuestion(about: String, answer: CompletableDeferred<Boolean>) {
    // Nothing may cover it, because the user has to read what would be deleted.
    bar.goHome()
    stage.clear()
    val shownAt = SystemClock.uptimeMillis()
    val box = cardBox()
    box.addView(words(context.getString(R.string.agent_question), 19f).apply { typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL) })
    box.addView(words("“$about”", 16.5f).apply { setTextColor(Brand.MIST) })
    val buttons = LinearLayout(context).apply { setPadding(0, dp(10), 0, 0) }
    buttons.addView(choice(context.getString(R.string.agent_no), Color.WHITE, Brand.INK) { answer.complete(false) })
    buttons.addView(
      choice(context.getString(R.string.agent_yes), Brand.CORAL, Color.WHITE) {
        // A tap that was already on its way to the app is no answer.
        if (SystemClock.uptimeMillis() - shownAt > TOO_SOON) answer.complete(true)
      }.apply { filterTouchesWhenObscured = true }
    )
    box.addView(buttons)
    putCard(box, isLow = true, room = dp(CARD_ROOM), isTouchable = true)
  }

  // ---- Cards

  private fun putCard(view: View, isLow: Boolean, room: Int, isTouchable: Boolean) {
    if (!isShown) return
    removeCard()
    val width = minOf(windows.currentWindowMetrics.bounds.width() - dp(24), dp(440))
    val place = overlayLayout(width, LayoutParams.WRAP_CONTENT, isTouchable).apply {
      gravity = (if (isLow) Gravity.BOTTOM else Gravity.TOP) or Gravity.CENTER_HORIZONTAL
      y = room
    }
    view.alpha = 0f
    view.translationY = dp(if (isLow) 28 else -28).toFloat()
    windows.addView(view, place)
    view.animate().alpha(1f).translationY(0f).setDuration(220).setInterpolator(DecelerateInterpolator(2f)).start()
    card = view
  }

  private fun removeCard() {
    card?.let {
      it.animate().cancel()
      windows.removeView(it)
    }
    card = null
  }

  private fun cardBox() = LinearLayout(context).apply {
    orientation = LinearLayout.VERTICAL
    background = GradientDrawable(GradientDrawable.Orientation.TL_BR, intArrayOf(mix(Brand.INK, Brand.SKY, 0.38f), Brand.INK)).apply {
      cornerRadius = dp(26).toFloat()
      setStroke(dp(1), Color.WHITE.withAlpha(0.45f))
    }
    setPadding(dp(20), dp(16), dp(20), dp(16))
  }

  private fun words(text: String, size: Float) = TextView(context).apply {
    this.text = text
    textSize = size
    setTextColor(Color.WHITE)
    maxLines = 6
    ellipsize = TextUtils.TruncateAt.END
    setPadding(0, dp(2), 0, dp(4))
  }

  private fun choice(text: String, back: Int, front: Int, onClick: () -> Unit) = TextView(context).apply {
    this.text = text
    textSize = 17f
    typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    gravity = Gravity.CENTER
    setTextColor(front)
    background = GradientDrawable().apply {
      setColor(back)
      cornerRadius = dp(26).toFloat()
    }
    minHeight = dp(52)
    layoutParams = LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f).apply { setMargins(dp(4), 0, dp(4), 0) }
    setOnClickListener { onClick() }
  }

  private fun dp(value: Int) = (value * density).roundToInt()

  private companion object {
    const val TELL = 7_000L
    const val TOO_SOON = 600L
    const val CARD_ROOM = 72
  }
}
