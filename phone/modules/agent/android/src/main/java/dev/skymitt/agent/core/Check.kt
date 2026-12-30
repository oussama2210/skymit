package dev.skymitt.agent.core

import dev.skymitt.agent.safety.Letters

internal enum class Outcome { CONFIRMED, UNSURE, FAILED }

/** Compares the screen before and after a step. "Something changed" is no proof. */
internal object Check {
  fun outcome(line: Line, before: ScreenView, after: ScreenView): Outcome {
    when (val expect = line.expect) {
      is Expect.See -> return if (Find.shows(expect.text, after)) Outcome.CONFIRMED else Outcome.FAILED
      is Expect.Gone -> return if (Find.shows(expect.text, after)) Outcome.FAILED else Outcome.CONFIRMED
      null -> {}
    }
    val typed = (line.step as? Step.Write)?.text ?: (line.step as? Step.Type)?.text
    if (typed != null) {
      val wanted = Letters.simple(typed)
      val fields = after.items.filter { it.role == Role.FIELD }
      return if (fields.any { wanted in Letters.simple(it.value) }) Outcome.CONFIRMED else Outcome.UNSURE
    }
    return if (line.step is Step.Open && before.app != after.app) Outcome.CONFIRMED else Outcome.UNSURE
  }

  /** What is new, gone or different. The AI gets only this after a step. */
  fun changes(before: ScreenView?, after: ScreenView): String {
    val head = "${after.appName}${if (after.title.isBlank() || after.title == after.appName) "" else " · ${after.title}"}"
    if (before == null || before.app != after.app) return "Now in $head:\n${list(after)}"
    val old = before.items.associateBy { it.number }
    val lines = after.items.mapNotNull { item ->
      val was = old[item.number]
      when {
        was == null -> "+ ${describe(item)}"
        was.looks != item.looks -> "~ ${describe(item)}"
        else -> null
      }
    }
    val now = after.items.mapTo(HashSet()) { it.number }
    val gone = before.items.filter { it.number !in now }.map { "#${it.number}" }
    if (lines.isEmpty() && gone.isEmpty()) return "Nothing that has a name changed in $head."
    // A long list of what is gone helps nobody.
    if (lines.size > after.items.size * 2 / 3) return "Now in $head:\n${list(after)}"
    return (listOf("Changed in $head:") + lines + listOfNotNull(gone.takeIf { it.isNotEmpty() }?.let { "- gone: ${it.joinToString(" ")}" }))
      .joinToString("\n")
  }

  fun list(screen: ScreenView): String {
    val lines = screen.items.map(::describe)
    val note = if (screen.isCut) listOf("(there is more that could not be read)") else emptyList()
    return if (lines.isEmpty()) "(nothing with a name; ask for a picture)" else (lines + note).joinToString("\n")
  }

  fun describe(item: Item): String = buildString {
    append("#${item.number} ${item.role.word}")
    if (item.name.isNotBlank()) append(" “${item.name}”")
    if (item.value.isNotBlank()) append(" = “${item.value}”")
    if (item.isPassword) append(" (only for the user)")
    item.isChecked?.let { append(if (it) " on" else " off") }
    if (!item.isEnabled) append(" disabled")
    if (item.isFocused) append(" focused")
    if (item.canScroll) append(" scrolls")
  }
}
