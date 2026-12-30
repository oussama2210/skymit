package dev.skymitt.agent.over

import android.graphics.Color
import android.graphics.Path
import androidx.core.graphics.PathParser

/** Our colours and shapes, from `docs/brand`. */
internal object Brand {
  val SKY = Color.rgb(0x17, 0x87, 0xe8)
  val PALE = Color.rgb(0xa8, 0xdc, 0xf5)
  val INK = Color.rgb(0x0a, 0x22, 0x2d)
  val DEEP = Color.rgb(0x0d, 0x43, 0x73)
  val CORAL = Color.rgb(0xf4, 0x50, 0x2f)
  val GREY = Color.rgb(0x7f, 0x93, 0x9d)
  val MIST = Color.rgb(0xc9, 0xe2, 0xef)

  /** The side of the drawing that the paths below belong to. */
  const val SIDE = 256f

  /** The cloud that is also a mitten, and its cuff. */
  val mitten: Path = path(
    "M45.47 130.89A6.12 6.12 0 0 0 43.13 127.25A34.68 34.68 0 0 1 53.34 66.34A6.12 6.12 0 0 0 57.58 61.09" +
      "A40.8 40.8 0 0 1 136.36 50.55A6.12 6.12 0 0 0 141.87 54.51A29.58 29.58 0 0 1 170.41 83.5" +
      "A6.12 6.12 0 0 0 181.66 86.72L187.26 78.1A23.46 23.46 0 0 1 226.61 103.65L186.53 165.38" +
      "A40.8 40.8 0 0 1 160.79 183.06L94.99 197.05A34.68 34.68 0 0 1 53.85 170.34Z"
  )
  val cuff: Path = path(
    "M94.39 213.86L162.23 199.44A16.32 16.32 0 0 1 169.02 231.37L101.17 245.79A16.32 16.32 0 0 1 94.39 213.86Z"
  )

  /** The pointer of Skymitt for Windows, a folded dart. Its tip is at 1,1 of 22. */
  val dart: Path = path("M1 1L22 9L12.5 12.5L9 22Z")
  val dartLight: Path = path("M1 1L12.5 12.5L9 22Z")
  val dartDark: Path = path("M1 1L22 9L12.5 12.5Z")

  private fun path(data: String): Path = PathParser.createPathFromPathData(data)
}

internal fun Int.withAlpha(alpha: Float) = Color.argb((alpha.coerceIn(0f, 1f) * 255).toInt(), Color.red(this), Color.green(this), Color.blue(this))

/** Between two colours. */
internal fun mix(from: Int, to: Int, share: Float): Int {
  fun one(a: Int, b: Int) = (a + (b - a) * share.coerceIn(0f, 1f)).toInt()
  return Color.rgb(one(Color.red(from), Color.red(to)), one(Color.green(from), Color.green(to)), one(Color.blue(from), Color.blue(to)))
}
