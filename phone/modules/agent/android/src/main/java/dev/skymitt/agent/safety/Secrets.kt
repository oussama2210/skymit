package dev.skymitt.agent.safety

/**
 * Finds secrets that an app shows as ordinary text, so that neither the list of
 * the screen nor a picture gives them to the AI.
 *
 * Card and bank account numbers have check digits, so they are hardly ever
 * mistaken for something else. A password can only be recognised by the words
 * in front of it.
 */
internal object Secrets {
  const val HIDDEN = "•••"

  fun shows(text: String) = hasNumber(text) || hasPassword(text)

  fun hide(text: String) = if (shows(text)) HIDDEN else text

  private fun hasNumber(text: String): Boolean =
    text.split(Regex("[^A-Za-z0-9 \\-\u00a0\u202f]")).any { piece ->
      val words = piece.split(Regex("[^A-Za-z0-9]")).filter { it.isNotEmpty() }
      words.indices.any { start ->
        val number = StringBuilder()
        words.drop(start).any { word ->
          number.append(word)
          isCard(number) || isAccount(number)
        }
      }
    }

  /** The check that all bank cards use (Luhn). */
  private fun isCard(number: CharSequence): Boolean {
    if (number.length !in 13..19 || !number.all { it in '0'..'9' } || number[0] == '0') return false
    val sum = number.reversed().mapIndexed { i, c ->
      val digit = (c - '0') * if (i % 2 == 1) 2 else 1
      digit / 10 + digit % 10
    }.sum()
    return sum % 10 == 0
  }

  /** The check of an international bank account number (IBAN). */
  private fun isAccount(number: CharSequence): Boolean {
    if (number.length !in 15..34) return false
    if (number[0] !in 'A'..'Z' || number[1] !in 'A'..'Z') return false
    if (number[2] !in '0'..'9' || number[3] !in '0'..'9') return false
    val moved = number.substring(4) + number.substring(0, 4)
    val rest = moved.fold(0) { rest, c ->
      val value = c.digitToInt(36)
      (rest * (if (value < 10) 10 else 100) + value) % 97
    }
    return rest == 1
  }

  /** Such as "Password: hunter2" or "Your verification code is 493 021". */
  private fun hasPassword(text: String): Boolean {
    val plain = text.lowercase().map { c ->
      when (c) {
        'é', 'è', 'ê' -> 'e'
        '\u00a0', '\u202f' -> ' '
        else -> c
      }
    }.joinToString("")
    return Lists.beforeSecret.any { word ->
      generateSequence(plain.indexOf(word)) { plain.indexOf(word, it + 1) }
        .takeWhile { it >= 0 }
        .any { at ->
          val isWhole = at == 0 || !plain[at - 1].isLetterOrDigit()
          isWhole && follows(plain.substring(at + word.length).trimStart())
        }
    }
  }

  private fun follows(after: String): Boolean {
    val verb = listOf("is", "est").firstOrNull { after.startsWith(it) }
    val marked = after.removePrefix(verb.orEmpty()).trimStart()
    if (marked.startsWith(':') || marked.startsWith('=')) {
      // "Password: required" is a hint, not a password.
      val value = firstWord(marked.drop(1))
      return value.length >= 3 && value.any { !it.isLetter() }
    }
    if (verb == null || !after.startsWith("$verb ")) return false
    val value = firstWord(marked)
    return value.length >= 3 && value.any { it.isDigit() }
  }

  private fun firstWord(text: String) = text.trimStart().takeWhile { !it.isWhitespace() }
}
