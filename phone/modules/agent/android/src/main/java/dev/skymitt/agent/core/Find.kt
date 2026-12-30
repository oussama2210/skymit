package dev.skymitt.agent.core

import dev.skymitt.agent.safety.Letters

/** Finds the one thing that the AI means, or says why that is not possible. */
internal object Find {
  sealed interface Found {
    data class One(val item: Item) : Found
    data class Problem(val why: String) : Found
  }

  fun one(target: Target, screen: ScreenView): Found = when (target) {
    is Target.Number -> screen.item(target.number)?.let(Found::One)
      ?: Found.Problem("#${target.number} is not on the screen any more")
    is Target.Name -> byName(target.name, screen)
    is Target.Place -> Found.Problem("a place has no number")
  }

  fun shows(text: String, screen: ScreenView): Boolean {
    val wanted = Letters.simple(text)
    return wanted.isNotEmpty() &&
      (screen.items.any { wanted in Letters.simple(it.name) || wanted in Letters.simple(it.value) } ||
        wanted in Letters.simple(screen.title))
  }

  private fun byName(name: String, screen: ScreenView): Found {
    val wanted = Letters.simple(name).ifEmpty { name.trim() }
    fun simple(item: Item) = Letters.simple(item.name).ifEmpty { item.name.trim() }
    val exact = screen.items.filter { simple(it) == wanted }
    val found = exact.ifEmpty {
      screen.items.filter { " $wanted " in " ${simple(it)} " }
    }
    // A text and the button around it often have the same name.
    val best = found.filter { it.canTap && it.isEnabled }.ifEmpty { found }
    return when (best.size) {
      0 -> Found.Problem("there is no “$name” on the screen")
      1 -> Found.One(best[0])
      else -> Found.Problem(
        "there are ${best.size} things named “$name”: " + best.take(6).joinToString(", ") { "#${it.number} ${it.role.word}" }
      )
    }
  }
}
