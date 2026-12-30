package dev.skymitt.agent.over

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.os.SystemClock
import android.view.View
import dev.skymitt.agent.loop.Hub
import dev.skymitt.agent.loop.Phase
import dev.skymitt.agent.loop.State
import expo.modules.kotlin.AppContext
import expo.modules.kotlin.views.ExpoView
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** What the mitten holds. Every state has a picture of its own, not only a colour. */
internal enum class Face { PLAIN, HEARS, THINKS, WORKS, SPEAKS, ASKS, HELD, PROBLEM }

internal val State.face
  get() = when (phase) {
    Phase.OFF, Phase.READY -> Face.PLAIN
    Phase.LISTENING -> if (isHeld) Face.HELD else Face.HEARS
    Phase.CONNECTING, Phase.THINKING -> Face.THINKS
    Phase.WORKING -> Face.WORKS
    Phase.SPEAKING -> Face.SPEAKS
    Phase.ASKING, Phase.YOUR_TURN -> Face.ASKS
    Phase.PROBLEM -> Face.PROBLEM
  }

/** Goes from 0 to 1 and back, gently. */
internal fun sway(now: Long, period: Float) = 0.5f - 0.5f * kotlin.math.cos(2 * PI.toFloat() * (now % (period * 1000).toLong()) / (period * 1000))

/** The glass cloud that is also a mitten. It moves only while something goes on. */
internal class CloudView(context: Context) : View(context) {
  private var face = Face.PLAIN
  private var level = 0f
  private var greetedAt = 0L
  private var changedAt = 0L

  /** Drawn once for each colour, because the glass costs much more than the rest. */
  private var glass: Bitmap? = null
  private var glassColor = 0

  private val fill = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
  private val line = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    style = Paint.Style.STROKE
    strokeCap = Paint.Cap.ROUND
    strokeJoin = Paint.Join.ROUND
  }
  private val sign = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    typeface = Typeface.create("sans-serif", Typeface.BOLD)
    textAlign = Paint.Align.CENTER
    textSize = 92f
  }
  private val box = RectF()

  fun show(face: Face) {
    if (face == this.face) return
    this.face = face
    changedAt = SystemClock.uptimeMillis()
    invalidate()
  }

  /** Waves to the user, once. */
  fun greet() {
    greetedAt = SystemClock.uptimeMillis()
    invalidate()
  }

  private val color get() = if (face == Face.PROBLEM) Brand.CORAL else if (face == Face.HELD) Brand.GREY else Brand.SKY

  override fun onDraw(canvas: Canvas) {
    val now = SystemClock.uptimeMillis()
    val mayMove = ValueAnimator.areAnimatorsEnabled()
    val isGreeting = mayMove && now - greetedAt < GREETING
    val isChanging = mayMove && now - changedAt < CHANGE
    val isAlive = mayMove && face != Face.PLAIN && face != Face.PROBLEM && face != Face.HELD
    val wanted = if (face == Face.HEARS || face == Face.SPEAKS) Hub.level else 0f
    level += (wanted - level) * if (wanted > level) 0.5f else 0.18f

    val side = min(width, height).toFloat()
    val x = width / 2f
    val y = height / 2f
    if (face == Face.HEARS || face == Face.SPEAKS) halo(canvas, x, y, side, now)

    canvas.save()
    canvas.translate(x, y)
    val breath = if (face == Face.ASKS && mayMove) 1 + 0.07f * sway(now, 1.6f) else 1 + 0.05f * level
    val pop = if (isChanging) 1 + 0.12f * sin(PI.toFloat() * (now - changedAt) / CHANGE) else 1f
    canvas.scale(breath * pop, breath * pop)
    if (isGreeting) {
      val t = (now - greetedAt) / 1000f
      canvas.rotate(20f * sin(t * 13f) * exp(-t * 1.9f))
    } else if (isAlive) {
      canvas.rotate(5f * (sway(now, 3.4f) - 0.5f))
    }
    val scale = side * SHARE / Brand.SIDE
    canvas.scale(scale, scale)
    canvas.translate(-126f, -128f)
    val picture = glass(scale)
    box.set(-ROOM, -ROOM, Brand.SIDE + ROOM, Brand.SIDE + ROOM)
    canvas.drawBitmap(picture, null, box, fill)
    canvas.translate(PALM_X, PALM_Y)
    drawFace(canvas, now, mayMove)
    canvas.restore()

    // 30 pictures a second are enough, and the waves of a greeting need all of them.
    if (isGreeting || isChanging) postInvalidateOnAnimation() else if (isAlive || level > 0.01f) postInvalidateDelayed(FRAME)
  }

  /** Shows from afar that the microphone or the voice is on, and how loud it is. */
  private fun halo(canvas: Canvas, x: Float, y: Float, side: Float, now: Long) {
    val color = if (face == Face.HEARS) Brand.SKY else Brand.PALE
    val rest = 0.36f + 0.02f * sway(now, 2.2f)
    fill.color = color.withAlpha(0.20f)
    canvas.drawCircle(x, y, side * min(rest + 0.14f * level, 0.5f), fill)
    fill.color = color.withAlpha(0.22f)
    canvas.drawCircle(x, y, side * min(rest - 0.03f + 0.09f * level, 0.5f), fill)
    fill.color = Color.BLACK
  }

  private fun drawFace(canvas: Canvas, now: Long, mayMove: Boolean) {
    fill.color = Color.WHITE
    line.color = Color.WHITE
    when (face) {
      Face.PLAIN -> {}
      Face.THINKS -> for (i in -1..1) {
        val up = if (mayMove) max(0f, sin(2 * PI.toFloat() * (now % 1000) / 1000 - i * 0.9f)) else 0f
        fill.color = Color.WHITE.withAlpha(0.6f + 0.4f * up)
        canvas.drawCircle(i * 32f, -12f * up, 11f, fill)
      }
      Face.HEARS -> {
        val size = 1 + 0.18f * level
        canvas.scale(size, size)
        box.set(-15f, -44f, 15f, 12f)
        canvas.drawRoundRect(box, 15f, 15f, fill)
        line.strokeWidth = 8f
        box.set(-29f, -30f, 29f, 28f)
        canvas.drawArc(box, 10f, 160f, false, line)
        canvas.drawLine(0f, 28f, 0f, 42f, line)
      }
      Face.SPEAKS -> for ((i, height) in BARS.withIndex()) {
        val beat = if (mayMove) 0.55f + 0.45f * sin(now / 90f + i * 1.7f) else 1f
        val half = max(8f, height * (0.25f + 0.9f * level * beat))
        val at = (i - 1.5f) * 22f
        box.set(at - 7f, -half, at + 7f, half)
        canvas.drawRoundRect(box, 7f, 7f, fill)
      }
      Face.WORKS -> {
        val step = if (mayMove) sway(now, 0.9f) * 8f - 4f else 0f
        canvas.translate(-34f - step, -34f - step)
        canvas.scale(3.2f, 3.2f)
        canvas.drawPath(Brand.dart, fill)
        fill.color = Brand.DEEP.withAlpha(0.28f)
        canvas.drawPath(Brand.dartLight, fill)
      }
      Face.ASKS, Face.PROBLEM -> {
        sign.color = Color.WHITE
        canvas.drawText(if (face == Face.ASKS) "?" else "!", 0f, 32f, sign)
      }
      Face.HELD -> {
        // A note of music.
        canvas.drawPath(NOTE, fill)
        line.strokeWidth = 9f
        canvas.drawLine(13f, 26f, 13f, -38f, line)
        canvas.drawLine(13f, -38f, 34f, -28f, line)
      }
    }
    fill.color = Color.BLACK
  }

  private fun glass(scale: Float): Bitmap {
    glass?.let { if (glassColor == color && it.width == size(scale)) return it }
    val picture = Bitmap.createBitmap(size(scale), size(scale), Bitmap.Config.ARGB_8888)
    val canvas = Canvas(picture)
    canvas.scale(scale, scale)
    canvas.translate(ROOM, ROOM)
    val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    val edge = Paint(Paint.ANTI_ALIAS_FLAG).apply {
      style = Paint.Style.STROKE
      strokeJoin = Paint.Join.ROUND
    }
    // A dark line around the white one, for light screens.
    edge.color = Brand.INK.withAlpha(0.22f)
    edge.strokeWidth = 17f
    canvas.drawPath(Brand.mitten, edge)
    canvas.drawPath(Brand.cuff, edge)
    paint.shader = LinearGradient(80f, 5f, 130f, 200f, mix(color, Color.WHITE, 0.45f), color, Shader.TileMode.CLAMP)
    canvas.drawPath(Brand.mitten, paint)
    canvas.save()
    canvas.clipPath(Brand.mitten)
    lobe(canvas, paint, 118f, 190f, 95f, mix(color, Brand.DEEP, 0.55f), 0.75f)
    lobe(canvas, paint, 92f, 28f, 52f, Color.WHITE, 0.62f)
    lobe(canvas, paint, 40f, 88f, 40f, Color.WHITE, 0.42f)
    lobe(canvas, paint, 212f, 88f, 34f, Color.WHITE, 0.45f)
    canvas.restore()
    paint.shader = LinearGradient(95f, 214f, 165f, 246f, Color.WHITE, mix(Brand.PALE, color, 0.12f), Shader.TileMode.CLAMP)
    canvas.drawPath(Brand.cuff, paint)
    edge.color = Color.WHITE.withAlpha(0.95f)
    edge.strokeWidth = 8f
    canvas.drawPath(Brand.mitten, edge)
    canvas.drawPath(Brand.cuff, edge)
    glass = picture
    glassColor = color
    return picture
  }

  private fun lobe(canvas: Canvas, paint: Paint, x: Float, y: Float, radius: Float, color: Int, strength: Float) {
    paint.shader = RadialGradient(x, y, radius, color.withAlpha(strength), color.withAlpha(0f), Shader.TileMode.CLAMP)
    canvas.drawCircle(x, y, radius, paint)
  }

  private fun size(scale: Float) = max(1, ((Brand.SIDE + 2 * ROOM) * scale).toInt())

  private companion object {
    /** The part of the view that the mitten takes. The rest is for the halo. */
    const val SHARE = 0.8f
    const val ROOM = 10f
    const val PALM_X = 108f
    const val PALM_Y = 122f
    const val GREETING = 1_900L
    const val CHANGE = 240L
    const val FRAME = 33L
    val BARS = floatArrayOf(30f, 52f, 40f, 58f)
    val NOTE = Path().apply { addOval(-14f, 14f, 17f, 38f, Path.Direction.CW) }
  }
}

/** The bars that follow the voice, in the open capsule. */
internal class Waves(context: Context) : View(context) {
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
  private var level = 0f

  /** Blue for the user, white for the AI. */
  var isUser = true

  override fun onDraw(canvas: Canvas) {
    val now = SystemClock.uptimeMillis()
    val wanted = Hub.level
    level += (wanted - level) * if (wanted > level) 0.55f else 0.2f
    val gap = height / 5.2f
    val count = (width / gap).toInt()
    for (i in 0 until count) {
      val place = abs(2f * i / (count - 1f) - 1f)
      val envelope = (1 - place * place)
      val beat = if (ValueAnimator.areAnimatorsEnabled()) 0.55f + 0.45f * sin(now / 110f + i * 0.85f) * sin(now / 260f - i * 0.31f) else 0.8f
      val half = height * (0.06f + 0.44f * level * envelope * beat)
      val x = gap * (i + 0.5f)
      paint.color = if (isUser) mix(Brand.SKY, Brand.PALE, 1 - place).withAlpha(0.95f) else Color.WHITE.withAlpha(0.45f + 0.5f * envelope)
      canvas.drawRoundRect(x - gap * 0.27f, height / 2f - half, x + gap * 0.27f, height / 2f + half, gap, gap, paint)
    }
    if (isShown) postInvalidateDelayed(33)
  }
}

/** The same cloud, big, on the first page of the app. */
class BigCloud(context: Context, appContext: AppContext) : ExpoView(context, appContext) {
  private val cloud = CloudView(context)
  private val onState: (State) -> Unit = { state -> post { cloud.show(state.face) } }

  init {
    addView(cloud, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
  }

  override fun onAttachedToWindow() {
    super.onAttachedToWindow()
    Hub.listen(onState)
    cloud.show(Hub.state.face)
    cloud.greet()
  }

  override fun onDetachedFromWindow() {
    Hub.forget(onState)
    super.onDetachedFromWindow()
  }
}
