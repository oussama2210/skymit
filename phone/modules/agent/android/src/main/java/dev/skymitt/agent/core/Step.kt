package dev.skymitt.agent.core

internal enum class Way { UP, DOWN, LEFT, RIGHT }

internal enum class Button { BACK, HOME, RECENTS, NOTIFICATIONS, ENTER }

/** How the AI names a thing. */
internal sealed interface Target {
  data class Number(val number: Int) : Target
  data class Name(val name: String) : Target

  /** A place in the last picture, from 0 to 1000 on both sides, and what the AI sees there. */
  data class Place(val x: Int, val y: Int, val label: String) : Target
}

internal sealed interface Step {
  data class Open(val app: String) : Step
  data class Go(val address: String) : Step
  data class Tap(val target: Target, val isLong: Boolean = false) : Step
  /** Replaces the text of a field. */
  data class Write(val target: Target, val text: String) : Step
  /** Types at the cursor. */
  data class Type(val text: String) : Step
  data class Press(val button: Button) : Step
  data class Scroll(val way: Way, val times: Int = 1, val inside: Target? = null) : Step
  data class ScrollTo(val name: String) : Step
  data class Swipe(val way: Way, val on: Target) : Step
  data class Wait(val seconds: Double) : Step
  data class WaitFor(val text: String) : Step
}

/** What the AI expects afterwards. */
internal sealed interface Expect {
  data class See(val text: String) : Expect
  data class Gone(val text: String) : Expect
}

internal data class Line(val step: Step, val expect: Expect? = null, val text: String)

internal class BadStep(message: String) : Exception(message)

/** Reads the lines of the AI, one step each. */
internal object Reader {
  private const val HELP = "use open, go, tap, long-press, write, type, press, scroll, swipe or wait"
  private const val MOST_WAIT = 10.0

  fun read(line: String): Line {
    val text = line.trim().trimEnd(';')
    val arrow = text.lastIndexOf(" -> ")
    val expect = if (arrow < 0) null else expect(text.substring(arrow + 4).trim())
    val step = step(if (expect == null) text else text.substring(0, arrow).trim())
    return Line(step, expect, text)
  }

  /** Text that is typed may contain an arrow too. */
  private fun expect(text: String): Expect? {
    val (word, rest) = split(text)
    return when {
      rest.isEmpty() -> null
      word == "see" -> Expect.See(unquote(rest))
      word == "gone" -> Expect.Gone(unquote(rest))
      else -> null
    }
  }

  private fun step(text: String): Step {
    val (word, rest) = split(text)
    if (rest.isEmpty() && word != "wait") throw BadStep("“$text”: $HELP")
    return when (word) {
      "open" -> Step.Open(unquote(rest))
      "go" -> Step.Go(address(unquote(rest)))
      "tap" -> Step.Tap(target(rest))
      "long-press" -> Step.Tap(target(rest), isLong = true)
      "write" -> {
        val at = rest.indexOf(" = ")
        if (at < 0) throw BadStep("“$text”: use write Field = text")
        Step.Write(target(rest.substring(0, at)), rest.substring(at + 3))
      }
      "type" -> Step.Type(rest)
      "press" -> Step.Press(
        when (rest.lowercase()) {
          "back" -> Button.BACK
          "home" -> Button.HOME
          "recents" -> Button.RECENTS
          "notifications" -> Button.NOTIFICATIONS
          "enter" -> Button.ENTER
          else -> throw BadStep("“$text”: press knows back, home, recents, notifications and enter")
        }
      )
      "scroll" -> scroll(rest)
      "swipe" -> {
        val (way, on) = split(rest)
        if (!on.startsWith("on ")) throw BadStep("“$text”: use swipe left on Name")
        Step.Swipe(way(way), target(on.removePrefix("on ")))
      }
      "wait" -> when {
        rest.startsWith("for ") -> Step.WaitFor(unquote(rest.removePrefix("for ")))
        else -> Step.Wait((rest.toDoubleOrNull() ?: 1.0).coerceIn(0.1, MOST_WAIT))
      }
      else -> throw BadStep("“$text”: $HELP")
    }
  }

  private fun scroll(rest: String): Step {
    val (first, more) = split(rest)
    if (first == "to") return Step.ScrollTo(unquote(more))
    val inside = more.substringAfter("in ", "").takeIf { it.isNotBlank() }?.let(::target)
    val times = more.substringBefore("in ").trim().toIntOrNull() ?: 1
    return Step.Scroll(way(first), times.coerceIn(1, 10), inside)
  }

  private fun way(word: String) = Way.entries.firstOrNull { it.name.equals(word, ignoreCase = true) }
    ?: throw BadStep("“$word”: use up, down, left or right")

  private fun target(text: String): Target {
    val name = text.trim()
    PLACE.matchEntire(name)?.let { place ->
      val (x, y, label) = place.destructured
      if (x.toInt() > 1000 || y.toInt() > 1000) throw BadStep("“$name”: places go from 0 to 1000")
      return Target.Place(x.toInt(), y.toInt(), unquote(label))
    }
    if (name.startsWith("at ")) throw BadStep("“$name”: say what is there: tap at 500,300 = Play")
    NUMBER.matchEntire(name)?.let { return Target.Number(it.groupValues[1].toInt()) }
    return Target.Name(unquote(name).ifEmpty { throw BadStep("a name is missing") })
  }

  /** Only web pages. Another kind of link could start something in any app. */
  private fun address(text: String): String {
    val address = if ("://" in text) text else "https://$text"
    val isWeb = Regex("https?://[^\\s/@]+\\.[^\\s/@]+(/\\S*)?", RegexOption.IGNORE_CASE).matches(address)
    if (!isWeb) throw BadStep("“$text”: go opens only web pages, such as example.org")
    return address
  }

  private fun split(text: String): Pair<String, String> {
    val word = text.takeWhile { !it.isWhitespace() }
    return word.lowercase() to text.drop(word.length).trim()
  }

  private fun unquote(text: String): String {
    val inner = text.trim()
    val isQuoted = inner.length >= 2 && (inner.first() to inner.last()) in QUOTES
    return if (isQuoted) inner.substring(1, inner.length - 1).trim() else inner
  }

  private val QUOTES = setOf('"' to '"', '“' to '”', '«' to '»')
  private val PLACE = Regex("at (\\d{1,4}), ?(\\d{1,4}) = (.+)")
  private val NUMBER = Regex("#(\\d{1,6})")
}
