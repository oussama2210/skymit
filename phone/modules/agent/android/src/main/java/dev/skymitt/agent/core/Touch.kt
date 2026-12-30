package dev.skymitt.agent.core

/** Where a finger goes down, and where it leaves. In pixels. */
internal data class Touch(val x: Int, val y: Int, val toX: Int = x, val toY: Int = y, val isLong: Boolean = false) {
  val isDrag get() = x != toX || y != toY
}

/** Shows the user what the hands do. */
internal interface Shows {
  /** Also moves our own windows out of the way, so call it before the touch. */
  suspend fun touch(touch: Touch)

  /** Something is written here. */
  suspend fun write(box: Box)
}
