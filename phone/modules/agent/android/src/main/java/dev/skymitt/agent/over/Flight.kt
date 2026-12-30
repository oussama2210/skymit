package dev.skymitt.agent.over

import kotlin.math.PI
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin

internal data class Spot(val x: Float, val y: Float)

/** A dot of the tail. The newest has the strength 1. */
internal data class Dot(val place: Spot, val strength: Float)

/**
 * How the pointer moves, as on Windows (`platform-win/src/motion.rs`): along an
 * arc that always goes over the top, with a gentle start and end. Times are in
 * milliseconds.
 */
internal class Flight(private val from: Spot, private val to: Spot, private val start: Long) {
  private val dx = to.x - from.x
  private val dy = to.y - from.y
  private val distance = max(hypot(dx, dy), 1f)

  /** Longer for a longer way. The agent never waits for it. */
  val time = (SHORTEST + distance * PER_PIXEL).coerceAtMost(LONGEST)

  private val bend = run {
    val rise = min(distance * RISE, MOST_RISE) * if (dx < 0) -1 else 1
    Spot(from.x + dx / 2 + dy / distance * rise, from.y + dy / 2 - dx / distance * rise)
  }

  fun head(now: Long) = at(ease(progress(now)))

  /** Where it was a moment ago, the oldest first. */
  fun tail(now: Long): List<Dot> {
    val head = head(now)
    return (DOTS downTo 1).mapNotNull { age ->
      val then = now - age * DOT
      val place = if (then > start) head(then) else return@mapNotNull null
      if (place == head) null else Dot(place, 1f - (age - 1f) / DOTS)
    }
  }

  /** In degrees. It leans into the move and is straight at both ends. */
  fun lean(now: Long) = dx / distance * MOST_LEAN * sin(PI.toFloat() * progress(now))

  fun hasArrived(now: Long) = now - start >= time

  private fun progress(now: Long) = ((now - start) / time).coerceIn(0f, 1f)

  private fun at(t: Float): Spot {
    val (a, b, c) = Triple((1 - t) * (1 - t), 2 * (1 - t) * t, t * t)
    return Spot(a * from.x + b * bend.x + c * to.x, a * from.y + b * bend.y + c * to.y)
  }

  companion object {
    const val DOTS = 9
    const val DOT = 18L
    private const val RISE = 0.22f
    private const val MOST_RISE = 220f
    private const val MOST_LEAN = 20f
    private const val SHORTEST = 160f
    private const val LONGEST = 320f
    private const val PER_PIXEL = 0.12f

    fun ease(t: Float) = if (t < 0.5f) 4 * t.pow(3) else 1 - (2 - 2 * t).pow(3) / 2
  }
}
