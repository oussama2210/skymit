package dev.skymitt.agent.over

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowManager
import android.view.WindowManager.LayoutParams
import android.view.animation.OvershootInterpolator
import android.widget.LinearLayout
import android.widget.TextView
import dev.skymitt.agent.R
import dev.skymitt.agent.loop.Hub
import dev.skymitt.agent.loop.Mark
import dev.skymitt.agent.loop.Phase
import dev.skymitt.agent.loop.State
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * The cloud at the top of the screen. At rest it is only the cloud. While
 * something goes on, it opens into a capsule with the live words, the voice as
 * waves, the last steps, and one button to end it.
 */
@SuppressLint("ClickableViewAccessibility")
internal class Bar(
  private val context: Context,
  private val windows: WindowManager,
  private val onCloud: () -> Unit,
  private val onButton: () -> Unit,
) {
  private val density = context.resources.displayMetrics.density
  private val main = Handler(Looper.getMainLooper())
  private val cloud = CloudView(context)
  private val title = label(15.5f, Color.WHITE, lines = 1).apply { typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL) }
  private val steps = label(13f, Brand.PALE, lines = 3)
  private val waves = Waves(context)
  private val words = label(14.5f, Brand.MIST, lines = 4)
  private val button = RoundButton(context)
  private val texts = LinearLayout(context).apply {
    orientation = LinearLayout.VERTICAL
    gravity = Gravity.CENTER_VERTICAL
    addView(title)
    addView(steps)
    addView(waves, LinearLayout.LayoutParams(LayoutParams.MATCH_PARENT, dp(24)))
    addView(words)
  }
  private val glass = Glass()

  val view = LinearLayout(context).apply {
    gravity = Gravity.CENTER_VERTICAL
    background = glass
    setPadding(dp(EDGE), dp(EDGE), dp(EDGE), dp(EDGE))
    addView(cloud, LinearLayout.LayoutParams(dp(CLOUD), dp(CLOUD)))
    addView(texts, LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f).apply { setMargins(dp(4), dp(6), dp(4), dp(6)) })
    addView(button, LinearLayout.LayoutParams(dp(BUTTON), dp(BUTTON)).apply { marginEnd = dp(4) })
  }

  val place: LayoutParams = overlayLayout(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT, isTouchable = true).apply {
    gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
  }

  private var isOpen = false
  private var opening: ValueAnimator? = null
  private var opened = 0f
  private var homeX = 0
  private var homeY = 0
  private var isAway = false
  private var last = State()

  /** The window is there. */
  private var isShown = false

  /** Nothing goes on, but there is something to read. */
  private var isNews = false
  private val rest = Runnable {
    isNews = false
    update(Hub.state)
  }

  init {
    texts.visibility = View.GONE
    button.visibility = View.GONE
    val finger = Finger()
    view.setOnTouchListener(finger)
    cloud.setOnTouchListener(finger)
    // For people who use a screen reader.
    cloud.contentDescription = context.getString(R.string.agent_talk)
    cloud.setOnClickListener { onCloud() }
    button.setOnClickListener { press() }
    button.setOnTouchListener { view, event ->
      // Stop when the finger comes down, not when it leaves.
      if (event.actionMasked == MotionEvent.ACTION_DOWN) view.performClick()
      true
    }
  }

  /** Where the dart comes from. */
  val center: Spot
    get() {
      val at = IntArray(2).also(cloud::getLocationOnScreen)
      return Spot(at[0] + cloud.width / 2f, at[1] + cloud.height / 2f)
    }

  fun begin(top: Int) {
    homeX = 0
    homeY = top + dp(2)
    isAway = false
    last = State()
    setOpen(false, isAnimated = false)
    place.x = homeX
    place.y = homeY
    windows.addView(view, place)
    isShown = true
    cloud.greet()
    view.alpha = 0f
    view.translationY = -dp(40).toFloat()
    view.animate().alpha(1f).translationY(0f).setDuration(320).start()
    showForAWhile(HELLO)
    update(Hub.state)
  }

  fun end() {
    isShown = false
    main.removeCallbacksAndMessages(null)
    view.animate().cancel()
    opening?.cancel()
    windows.removeView(view)
  }

  // ---- What it shows

  fun update(state: State) {
    if (!isShown) return
    val old = last
    last = state
    val isBusy = state.phase.isBusy
    cloud.show(state.face)
    title.text = titleOf(state)
    val face = state.face
    val hasWaves = face == Face.HEARS || face == Face.SPEAKS
    waves.isUser = face == Face.HEARS
    waves.visibility = if (hasWaves) View.VISIBLE else View.GONE
    show(steps, if (state.phase == Phase.WORKING || state.phase == Phase.THINKING) stepsOf(state) else "")
    show(words, wordsOf(state))
    words.alpha = if (state.phase == Phase.LISTENING && state.heard.isBlank()) 0.65f else 1f
    button.isStop = isBusy && state.phase != Phase.LISTENING && state.phase != Phase.CONNECTING
    button.contentDescription = context.getString(
      if (button.isStop) R.string.agent_stop else if (isBusy) R.string.agent_end_talk else R.string.agent_close
    )
    glass.color = when (face) {
      Face.PROBLEM -> Brand.CORAL
      Face.HELD -> Brand.GREY
      else -> Brand.SKY
    }
    glass.isAlive = isBusy

    if (isBusy) isNews = false
    // Who ends the talk has read the answer already.
    val isAnswer = old.phase.isBusy && old.phase != Phase.LISTENING && state.said.isNotBlank()
    val isFresh = isAnswer || (state.line != old.line && state.line.isNotBlank())
    if (!isBusy && isFresh) showForAWhile(if (state.phase == Phase.PROBLEM) PROBLEM else NEWS)
    setOpen(isBusy || isNews)
    if (isAway && (!isBusy || state.phase == Phase.LISTENING || state.phase == Phase.ASKING || state.phase == Phase.SPEAKING)) goHome()
    keepAwake(isBusy)
  }

  private fun titleOf(state: State): String = when (state.phase) {
    Phase.OFF, Phase.READY -> state.line.ifEmpty { context.getString(R.string.agent_talk) }
    Phase.CONNECTING -> state.line.ifEmpty { context.getString(R.string.agent_connecting) }
    Phase.LISTENING -> if (state.isHeld) context.getString(R.string.agent_held) else state.line.ifEmpty { context.getString(R.string.agent_listening) }
    Phase.THINKING -> context.getString(R.string.agent_thinking)
    Phase.WORKING -> state.line.ifEmpty { context.getString(R.string.agent_working) }
    Phase.SPEAKING -> context.getString(R.string.agent_name)
    Phase.ASKING -> context.getString(R.string.agent_waiting)
    Phase.YOUR_TURN -> context.getString(R.string.agent_you_do)
    Phase.PROBLEM -> context.getString(R.string.agent_trouble)
  }

  private fun wordsOf(state: State): String = when (state.phase) {
    Phase.PROBLEM -> state.line
    Phase.ASKING, Phase.YOUR_TURN, Phase.CONNECTING -> ""
    Phase.LISTENING -> when {
      state.isHeld -> context.getString(R.string.agent_held_why)
      state.heard.isNotBlank() -> "“${end(state.heard)}”"
      state.said.isNotBlank() -> end(state.said)
      else -> context.getString(R.string.agent_say)
    }
    Phase.THINKING -> if (state.heard.isBlank()) "" else "“${end(state.heard)}”"
    else -> end(state.said)
  }

  /** The last steps that are over. The one that runs is the title. */
  private fun stepsOf(state: State) = state.steps.filter { it.second != Mark.RUNNING }.takeLast(3).joinToString("\n") { (text, mark) ->
    (if (mark == Mark.FAILED) "✗  " else "✓  ") + text
  }

  /** The newest words count, so a long text loses its beginning. */
  private fun end(text: String): String {
    val all = text.trim()
    return if (all.length <= LONGEST) all else "… " + all.takeLast(LONGEST).substringAfter(' ')
  }

  private fun show(view: TextView, text: String) {
    if (view.text.toString() != text) view.text = text
    view.visibility = if (text.isEmpty()) View.GONE else View.VISIBLE
  }

  private fun showForAWhile(time: Long) {
    isNews = true
    main.removeCallbacks(rest)
    main.postDelayed(rest, time)
  }

  private fun press() {
    view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
    if (!last.phase.isBusy) {
      main.removeCallbacks(rest)
      rest.run()
    }
    onButton()
  }

  /** While something goes on, the screen must not turn itself off. That would end the talk. */
  private fun keepAwake(isOn: Boolean) {
    val flags = if (isOn) place.flags or LayoutParams.FLAG_KEEP_SCREEN_ON else place.flags and LayoutParams.FLAG_KEEP_SCREEN_ON.inv()
    if (flags == place.flags) return
    place.flags = flags
    move()
  }

  // ---- Opening and closing

  private fun setOpen(isOpen: Boolean, isAnimated: Boolean = true) {
    if (isOpen == this.isOpen) return
    this.isOpen = isOpen
    opening?.cancel()
    if (isOpen) {
      texts.visibility = View.VISIBLE
      button.visibility = View.VISIBLE
      place.width = openWidth()
      place.x = 0
      move()
    }
    if (!isAnimated || !ValueAnimator.areAnimatorsEnabled()) {
      setOpened(if (isOpen) 1f else 0f)
      return if (isOpen) Unit else closed()
    }
    opening = ValueAnimator.ofFloat(opened, if (isOpen) 1f else 0f).apply {
      duration = if (isOpen) 380 else 220
      if (isOpen) interpolator = OvershootInterpolator(0.9f)
      addUpdateListener { setOpened(it.animatedValue as Float) }
      start()
    }
    if (!isOpen) main.postDelayed({ if (!this.isOpen) closed() }, 240)
  }

  private fun closed() {
    texts.visibility = View.GONE
    button.visibility = View.GONE
    place.width = LayoutParams.WRAP_CONTENT
    if (!isAway) place.x = homeX
    cloud.translationX = 0f
    move()
  }

  /** 0 is only the cloud in the middle, 1 the whole capsule. */
  private fun setOpened(value: Float) {
    opened = value
    glass.opened = value
    val way = if (place.width > 0) (place.width - dp(CLOUD + 2 * EDGE)) / 2f + homeX else 0f
    cloud.translationX = way * (1 - value)
    val inside = ((value - 0.45f) / 0.55f).coerceIn(0f, 1f)
    texts.alpha = inside
    button.alpha = inside
    val size = 0.6f + 0.4f * inside
    button.scaleX = size
    button.scaleY = size
  }

  private fun openWidth(): Int = minOf(windows.currentWindowMetrics.bounds.width() - dp(16), dp(420))

  // ---- Its place

  fun covers(x: Int, y: Int): Boolean {
    val at = IntArray(2).also(view::getLocationOnScreen)
    val room = dp(6)
    return x in at[0] - room..at[0] + view.width + room && y in at[1] - room..at[1] + view.height + room
  }

  /** To the other end of the screen, so that a touch does not hit it. */
  fun moveAwayFrom(touchY: Int) {
    val height = windows.currentWindowMetrics.bounds.height()
    isAway = true
    place.y = if (touchY < height / 2) height - view.height - dp(110) else homeY.coerceAtMost(height / 3)
    move()
    arrive()
  }

  fun goHome() {
    if (!isAway) return
    isAway = false
    place.y = homeY
    move()
    arrive()
  }

  private fun arrive() {
    if (!ValueAnimator.areAnimatorsEnabled()) return
    view.alpha = 0f
    view.animate().alpha(1f).setDuration(160).start()
  }

  private fun move() {
    if (isShown) windows.updateViewLayout(view, place)
  }

  // ---- Its parts

  private fun label(size: Float, color: Int, lines: Int) = TextView(context).apply {
    textSize = size
    setTextColor(color)
    maxLines = lines
    ellipsize = TextUtils.TruncateAt.END
    setLineSpacing(0f, 1.08f)
  }

  private fun dp(value: Int) = (value * density).roundToInt()

  /** A tap on the cloud, or a way to move it. */
  private inner class Finger : View.OnTouchListener {
    private var startX = 0f
    private var startY = 0f
    private var fromX = 0
    private var fromY = 0
    private var isMoving = false
    private val slop = ViewConfiguration.get(context).scaledTouchSlop

    override fun onTouch(view: View, event: MotionEvent): Boolean {
      when (event.actionMasked) {
        MotionEvent.ACTION_DOWN -> {
          startX = event.rawX
          startY = event.rawY
          fromX = place.x
          fromY = place.y
          isMoving = false
          cloud.animate().scaleX(0.88f).scaleY(0.88f).setDuration(90).start()
        }
        MotionEvent.ACTION_MOVE -> {
          val dx = event.rawX - startX
          val dy = event.rawY - startY
          if (abs(dx) > slop || abs(dy) > slop) isMoving = true
          if (isMoving) moveBy(dx.roundToInt(), dy.roundToInt())
        }
        MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
          cloud.animate().scaleX(1f).scaleY(1f).setDuration(260).setInterpolator(OvershootInterpolator(3f)).start()
          if (!isMoving && event.actionMasked == MotionEvent.ACTION_UP) {
            this@Bar.view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
            cloud.performClick()
          }
        }
      }
      return true
    }

    private fun moveBy(dx: Int, dy: Int) {
      val screen = windows.currentWindowMetrics.bounds
      if (!isOpen) {
        val most = (screen.width() - view.width) / 2
        homeX = (fromX + dx).coerceIn(-most, max(most, -most))
        place.x = homeX
      }
      homeY = (fromY + dy).coerceIn(0, max(0, screen.height() - view.height - dp(48)))
      place.y = homeY
      isAway = false
      move()
    }
  }

  /** Dark glass with a white edge. It grows from the cloud to the whole capsule. */
  private inner class Glass : Drawable() {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val edge = Paint(Paint.ANTI_ALIAS_FLAG).apply {
      style = Paint.Style.STROKE
      strokeWidth = 1.2f * density
    }
    private val box = RectF()
    private var height = 0f

    var opened = 0f
      set(value) {
        field = value
        invalidateSelf()
      }
    var color = Brand.SKY
      set(value) {
        field = value
        invalidateSelf()
      }
    var isAlive = false

    override fun draw(canvas: Canvas) {
      if (opened <= 0.01f) return
      val room = 4 * density
      val full = bounds.height() - 2 * room
      // The text can grow by a line. The glass follows gently.
      val isAnimated = ValueAnimator.areAnimatorsEnabled()
      height = if (height == 0f || height > full || !isAnimated) full else height + (full - height) * 0.3f
      if (full - height > 1) view.postInvalidateOnAnimation()
      val strength = (opened * 2).coerceIn(0f, 1f)
      val half = (CLOUD * density + (bounds.width() - 2 * room - CLOUD * density) * opened.coerceAtMost(1.02f)) / 2
      box.set(bounds.exactCenterX() - half, bounds.top + room, bounds.exactCenterX() + half, bounds.top + room + height)
      val radius = minOf(box.height() / 2, 30 * density)
      paint.setShadowLayer(3.5f * density, 0f, 1.5f * density, Color.BLACK.withAlpha(0.35f * strength))
      paint.shader = LinearGradient(
        box.left, box.top, box.right, box.bottom,
        mix(Brand.INK, color, 0.42f).withAlpha(0.97f * strength), Brand.INK.withAlpha(0.95f * strength), Shader.TileMode.CLAMP,
      )
      canvas.drawRoundRect(box, radius, radius, paint)
      paint.clearShadowLayer()
      // Light from above, as on glass.
      paint.shader = LinearGradient(
        0f, box.top, 0f, box.top + box.height() * 0.55f, Color.WHITE.withAlpha(0.16f * strength), Color.WHITE.withAlpha(0f), Shader.TileMode.CLAMP,
      )
      canvas.drawRoundRect(box, radius, radius, paint)
      edge.shader = LinearGradient(
        0f, box.top, 0f, box.bottom, Color.WHITE.withAlpha(0.75f * strength), (if (isAlive) color else Color.WHITE).withAlpha(0.35f * strength), Shader.TileMode.CLAMP,
      )
      canvas.drawRoundRect(box, radius, radius, edge)
    }

    override fun setAlpha(alpha: Int) = Unit

    override fun setColorFilter(filter: ColorFilter?) = Unit

    @Deprecated("Android still asks for it")
    override fun getOpacity() = PixelFormat.TRANSLUCENT
  }

  private companion object {
    const val CLOUD = 60
    const val BUTTON = 46
    const val EDGE = 6
    const val LONGEST = 170
    const val HELLO = 5_000L
    const val NEWS = 8_000L
    const val PROBLEM = 20_000L
  }
}

/** A square to stop the task, or a cross to end the conversation. */
internal class RoundButton(context: Context) : View(context) {
  private val density = resources.displayMetrics.density
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG)

  var isStop = false
    set(value) {
      if (field == value) return
      field = value
      invalidate()
    }

  override fun onDraw(canvas: Canvas) {
    val x = width / 2f
    val y = height / 2f
    paint.style = Paint.Style.FILL
    paint.color = if (isStop) Brand.CORAL else Color.WHITE.withAlpha(0.18f)
    canvas.drawCircle(x, y, minOf(x, y) - 3 * density, paint)
    paint.color = Color.WHITE
    val size = (if (isStop) 6.5f else 6f) * density
    if (isStop) return canvas.drawRoundRect(x - size, y - size, x + size, y + size, 2.5f * density, 2.5f * density, paint)
    paint.style = Paint.Style.STROKE
    paint.strokeWidth = 2.4f * density
    paint.strokeCap = Paint.Cap.ROUND
    canvas.drawLine(x - size, y - size, x + size, y + size, paint)
    canvas.drawLine(x - size, y + size, x + size, y - size, paint)
  }
}

/** A window over all apps. The accessibility access allows it. */
internal fun overlayLayout(width: Int, height: Int, isTouchable: Boolean): LayoutParams {
  var flags = LayoutParams.FLAG_NOT_FOCUSABLE or LayoutParams.FLAG_LAYOUT_IN_SCREEN or LayoutParams.FLAG_LAYOUT_NO_LIMITS or
    LayoutParams.FLAG_HARDWARE_ACCELERATED
  if (!isTouchable) flags = flags or LayoutParams.FLAG_NOT_TOUCHABLE
  return LayoutParams(width, height, LayoutParams.TYPE_ACCESSIBILITY_OVERLAY, flags, PixelFormat.TRANSLUCENT).apply {
    gravity = Gravity.TOP or Gravity.START
    // Places are counted from the corner of the screen, not from below the clock.
    fitInsetsTypes = 0
    layoutInDisplayCutoutMode = LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
  }
}
