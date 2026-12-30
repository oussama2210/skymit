package dev.skymitt.agent.core

/** A task that the user kept, to do it again without the AI. It stays on this phone. */
internal data class Kept(val name: String, val steps: List<String>)

/** Writes a step so that it still works tomorrow. Numbers only live as long as the screen. */
internal object Again {
  /** Null if the thing has no clear name, or if the step was only a place in a picture. */
  fun text(line: Line, item: Item?, screen: ScreenView): String? {
    fun name(target: Target): String? {
      if (target is Target.Place || item == null) return null
      val name = item.name.trim()
      if (name.isEmpty() || name.any { it in "“”\n" } || " -> " in name || " = " in name) return null
      val found = Find.one(Target.Name(name), screen)
      return if (found is Find.Found.One && found.item.number == item.number) "“$name”" else null
    }

    val expected = when (val expect = line.expect) {
      is Expect.See -> " -> see “${expect.text}”"
      is Expect.Gone -> " -> gone “${expect.text}”"
      null -> ""
    }
    val step = when (val step = line.step) {
      is Step.Tap -> name(step.target)?.let { (if (step.isLong) "long-press " else "tap ") + it }
      is Step.Write -> name(step.target)?.let { "write $it = ${step.text}" }
      is Step.Swipe -> name(step.on)?.let { "swipe ${step.way.name.lowercase()} on $it" }
      is Step.Scroll -> {
        val inside = step.inside?.let { name(it) ?: return null }
        "scroll ${step.way.name.lowercase()} ${step.times}" + if (inside == null) "" else " in $inside"
      }
      else -> return line.text
    }
    return step?.plus(expected)
  }
}
