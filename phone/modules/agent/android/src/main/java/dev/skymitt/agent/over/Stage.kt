package dev.skymitt.agent.over

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.os.SystemClock
import android.view.View
import dev.skymitt.agent.core.Box
import dev.skymitt.agent.core.Touch

/**
 * Shows over the whole screen what the agent does: the dart that flies to a
 * place, a cloud-shaped puff where it taps, and a frame around what it means.
 * No touch lands here. The window is gone while there is nothing to show.
 */
internal class Stage(context: Context) : View(context) {
  private val density = resources.displayMetrics.density
  private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
  private val line = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    style = Paint.Style.STROKE
    strokeJoin = Paint.Join.ROUND
    strokeCap = Paint.Cap.ROUND
  }

  private var flight: Flight? = null
  private var place: Spot? = null
  private var touch: Touch? = null
  private var landedAt = 0L
  private var lastAt = 0L
  private var frame: RectF? = null
  private var frameSince = 0L

  /** For how long the frame stays. Null if until [clear]. */
  private var frameTime: Long? = null

  init {
    visibility = GONE
  }

  /** The dart flies there. Without a place yet, it comes out of the cloud. */
  fun show(touch: Touch, from: Spot) {
    val now = SystemClock.uptimeMillis()
    // The same touch again, because the app did not take the first way.
    if (touch == this.touch && now - lastAt < SAME) return
    val to = Spot(touch.x.toFloat(), touch.y.toFloat())
    val start = place?.takeIf { now - lastAt < STAYS } ?: from
    this.touch = touch
    flight = Flight(start, to, if (ValueAnimator.areAnimatorsEnabled()) now else 0)
    landedAt = 0
    lastAt = now
    begin()
  }

  /** A frame around something. The dart points at it too. */
  fun frame(box: Box, from: Spot, isBrief: Boolean) {
    val room = 5 * density
    frame = RectF(box.left - room, box.top - room, box.right + room, box.bottom + room)
    frameSince = SystemClock.uptimeMillis()
    frameTime = if (isBrief) BRIEF else null
    if (!isBrief) show(Touch(box.centerX, box.centerY), from) else begin()
  }

  fun clear() {
    flight = null
    place = null
    touch = null
    frame = null
    visibility = GONE
  }

  private fun begin() {
    visibility = VISIBLE
    invalidate()
  }

  override fun onDraw(canvas: Canvas) {
    val now = SystemClock.uptimeMillis()
    val hasFrame = drawFrame(canvas, now)
    val hasDart = drawDart(canvas, now)
    if (hasFrame || hasDart) postInvalidateOnAnimation() else post { if (frame == null && flight == null) visibility = GONE }
  }

  /** False if there is none any more. */
  private fun drawFrame(canvas: Canvas, now: Long): Boolean {
    val frame = frame ?: return false
    val age = now - frameSince
    val limit = frameTime
    if (limit != null && age > limit) {
      this.frame = null
      return false
    }
    val strength = if (limit == null) 1f else ((limit - age) / 250f).coerceAtMost(1f)
    // It closes in on the thing, so that the eye finds it.
    val grow = if (ValueAnimator.areAnimatorsEnabled()) 26 * density * (1 - Flight.ease((age / 260f).coerceAtMost(1f))) else 0f
    val breath = if (limit == null) 3 * density * sway(now, 1.4f) else 0f
    val box = RectF(frame).apply { inset(-grow - breath, -grow - breath) }
    val radius = 14 * density
    fill.color = Brand.SKY.withAlpha(0.10f * strength)
    canvas.drawRoundRect(box, radius, radius, fill)
    line.color = Color.WHITE.withAlpha(0.95f * strength)
    line.strokeWidth = 5.5f * density
    canvas.drawRoundRect(box, radius, radius, line)
    line.color = Brand.SKY.withAlpha(strength)
    line.strokeWidth = 3 * density
    canvas.drawRoundRect(box, radius, radius, line)
    return true
  }

  private fun drawDart(canvas: Canvas, now: Long): Boolean {
    val flight = flight ?: return false
    val touch = touch ?: return false
    val isStaying = frame != null && frameTime == null
    if (!isStaying && now - lastAt > STAYS + FADE) {
      this.flight = null
      place = null
      this.touch = null
      return false
    }
    val strength = if (isStaying) 1f else 1 - ((now - lastAt - STAYS) / FADE.toFloat()).coerceIn(0f, 1f)
    if (landedAt == 0L && flight.hasArrived(now)) landedAt = now
    var head = flight.head(now)
    val sinceLanding = if (landedAt == 0L) 0L else now - landedAt
    if (landedAt != 0L && touch.isDrag) {
      val t = Flight.ease((sinceLanding / DRAG).coerceAtMost(1f))
      val end = Spot(head.x + (touch.toX - head.x) * t, head.y + (touch.toY - head.y) * t)
      line.color = Brand.SKY.withAlpha(0.35f * strength * (1 - t * 0.6f))
      line.strokeWidth = 16 * density
      canvas.drawLine(head.x, head.y, end.x, end.y, line)
      head = end
    }
    place = head
    for (dot in flight.tail(now)) {
      val radius = (1.5f + 4 * dot.strength) * density
      fill.color = Color.WHITE.withAlpha(0.8f * dot.strength)
      canvas.drawCircle(dot.place.x, dot.place.y, radius + 1.2f * density, fill)
      fill.color = Brand.SKY.withAlpha(0.9f * dot.strength)
      canvas.drawCircle(dot.place.x, dot.place.y, radius, fill)
    }
    if (landedAt != 0L && !touch.isDrag && !isStaying) puff(canvas, head, sinceLanding, touch.isLong)
    dart(canvas, head, flight.lean(now), sinceLanding, strength)
    return true
  }

  /** The outline of our cloud, growing and fading. */
  private fun puff(canvas: Canvas, at: Spot, age: Long, isLong: Boolean) {
    val time = if (isLong) 800f else 460f
    if (age > time) return
    val t = age / time
    val size = (0.12f + 0.24f * (1 - (1 - t) * (1 - t))) * density
    canvas.save()
    canvas.translate(at.x, at.y)
    canvas.scale(size, size)
    canvas.translate(-115f, -125f)
    fill.color = Brand.SKY.withAlpha(0.25f * (1 - t))
    canvas.drawPath(Brand.mitten, fill)
    line.color = Color.WHITE.withAlpha(0.9f * (1 - t))
    line.strokeWidth = 22f
    canvas.drawPath(Brand.mitten, line)
    line.color = Brand.SKY.withAlpha(1 - t)
    line.strokeWidth = 12f
    canvas.drawPath(Brand.mitten, line)
    canvas.restore()
  }

  private fun dart(canvas: Canvas, at: Spot, lean: Float, sinceLanding: Long, strength: Float) {
    // A short press, as if it pushed the glass.
    val press = if (sinceLanding in 1..PRESS) 1 - 0.22f * kotlin.math.sin(Math.PI.toFloat() * sinceLanding / PRESS) else 1f
    val size = 1.5f * density * press
    canvas.save()
    canvas.translate(at.x, at.y)
    canvas.rotate(lean)
    canvas.scale(size, size)
    canvas.translate(-1f, -1f)
    line.color = Brand.INK.withAlpha(0.28f * strength)
    line.strokeWidth = 7f
    canvas.drawPath(Brand.dart, line)
    line.color = Color.WHITE.withAlpha(strength)
    line.strokeWidth = 5f
    canvas.drawPath(Brand.dart, line)
    fill.color = Color.WHITE.withAlpha(strength)
    canvas.drawPath(Brand.dart, fill)
    fill.color = mix(Brand.INK, Brand.SKY, 0.2f).withAlpha(strength)
    canvas.drawPath(Brand.dartDark, fill)
    fill.color = Brand.SKY.withAlpha(strength)
    canvas.drawPath(Brand.dartLight, fill)
    canvas.restore()
  }

  private companion object {
    const val SAME = 500L
    const val STAYS = 1_600L
    const val FADE = 260L
    const val BRIEF = 1_100L
    const val PRESS = 200L
    const val DRAG = 320f
  }
}
