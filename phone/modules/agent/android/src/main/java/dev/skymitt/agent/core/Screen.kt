package dev.skymitt.agent.core

/** A place on the screen, in pixels. */
internal data class Box(val left: Int, val top: Int, val right: Int, val bottom: Int) {
  val centerX get() = (left + right) / 2
  val centerY get() = (top + bottom) / 2
  val isEmpty get() = right <= left || bottom <= top

  fun contains(x: Int, y: Int) = x in left until right && y in top until bottom
}

internal enum class Role(val word: String) {
  BUTTON("button"), FIELD("field"), SWITCH("switch"), LIST("list"), IMAGE("image"), TEXT("text"), ITEM("item")
}

/** One thing on the screen. Its number stays the same as long as the thing is there. */
internal data class Item(
  val number: Int,
  val role: Role,
  /** Never the content of a password field. */
  val name: String,
  val value: String = "",
  val box: Box,
  val isPassword: Boolean = false,
  val isEnabled: Boolean = true,
  val isFocused: Boolean = false,
  val isChecked: Boolean? = null,
  val canTap: Boolean = false,
  val canScroll: Boolean = false,
) {
  /** Without the number, the place and the focus, to see if something about it changed. */
  val looks get() = listOf(role, name, value, isEnabled, isChecked)
}

/** What was on the screen at one moment. */
internal data class ScreenView(
  val id: Long,
  /** The package, such as `com.android.settings`. */
  val app: String,
  val appName: String,
  val title: String,
  val width: Int,
  val height: Int,
  val items: List<Item>,
  /** Android asks for a permission or wants to install something. */
  val isSystemQuestion: Boolean = false,
  /** There was more than could be read. */
  val isCut: Boolean = false,
) {
  fun item(number: Int) = items.firstOrNull { it.number == number }

  /** The smallest thing at this place. */
  fun at(x: Int, y: Int) = items.filter { it.box.contains(x, y) }
    .minByOrNull { (it.box.right - it.box.left).toLong() * (it.box.bottom - it.box.top) }

  val focused get() = items.firstOrNull { it.isFocused && it.role == Role.FIELD }
}
