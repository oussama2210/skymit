package dev.skymitt.agent.safety

import org.json.JSONObject

/**
 * The word lists that Android and iPhone share, from `phone/shared/words.json`.
 * They are written in small letters, without accents and punctuation.
 */
internal object Lists {
  private val all: JSONObject by lazy {
    val file = checkNotNull(Lists::class.java.getResourceAsStream("/words.json")) { "words.json is missing" }
    JSONObject(file.bufferedReader().use { it.readText() })
  }

  val delete by lazy { list("delete") }
  val secretField by lazy { list("secretField") }
  val beforeSecret by lazy { list("beforeSecret") }
  val yes by lazy { list("yes") }
  val no by lazy { list("no") }
  val stop by lazy { list("stop") }
  val end by lazy { list("end") }

  private fun list(name: String): List<String> {
    val items = all.getJSONArray(name)
    return List(items.length()) { items.getString(it) }
  }
}

/** Finds words in names that an app, a web page or an email chose. */
internal object Words {
  /** Whether something with this name deletes. */
  fun deletes(name: String) = containsAny(name, Lists.delete)

  /** Whether a field with this name must never be typed into. */
  fun isSecretField(name: String) = containsAny(name, Lists.secretField)

  private fun containsAny(name: String, phrases: List<String>): Boolean {
    val readings = readings(name)
    return phrases.any { phrase ->
      val wanted = phrase.split(' ')
      readings.any { words -> words.windowed(wanted.size).any { it == wanted } }
    }
  }

  /**
   * A name can be written to avoid a word list. So there are three readings:
   * plain, split at capitals ("sendMessage"), and joined ("S E N D").
   */
  private fun readings(name: String): Set<List<String>> {
    val plain = mutableListOf(StringBuilder())
    val split = mutableListOf(StringBuilder())
    var afterSmallLetter = false
    for (c in Letters.visible(name)) {
      if (!c.isLetter()) {
        plain += StringBuilder()
        split += StringBuilder()
        afterSmallLetter = false
        continue
      }
      if (c.isUpperCase() && afterSmallLetter) split += StringBuilder()
      afterSmallLetter = c.isLowerCase()
      val letter = Letters.plain(c.lowercaseChar())
      plain.last().append(letter)
      split.last().append(letter)
    }
    val words = plain.map { it.toString() }.filter { it.isNotEmpty() }
    return buildSet {
      add(words)
      add(split.map { it.toString() }.filter { it.isNotEmpty() })
      if (words.size > 1 && words.all { it.length == 1 }) add(listOf(words.joinToString("")))
    }
  }
}

internal object Letters {
  /** Small letters, no accents or punctuation, one space between words. */
  fun simple(text: String): String =
    buildString {
      for (c in visible(text).lowercase()) if (c.isLetterOrDigit()) append(plain(c)) else append(' ')
    }.split(' ').filter { it.isNotEmpty() }.joinToString(" ")

  /** Without characters that nobody can see but that would split a word. */
  fun visible(text: String): String = text.filterNot { c ->
    c == '\u00ad' || c == '\u034f' || c == '\u061c' || c == '\u180e' || c == '\ufeff' ||
      c in '\u200b'..'\u200f' || c in '\u202a'..'\u202e' || c in '\u2060'..'\u206f' ||
      c in '\u0300'..'\u036f' || c in '\ufe00'..'\ufe0f'
  }

  /** The plain letter for one with an accent, or for one from another alphabet that looks the same. */
  fun plain(c: Char): String = when (c) {
    in 'a'..'z', in '0'..'9' -> c.toString()
    in 'ａ'..'ｚ' -> ('a' + (c - 'ａ')).toString()
    'à', 'á', 'â', 'ã', 'ä', 'å', 'а', 'α' -> "a"
    'в', 'β' -> "b"
    'ç', 'с' -> "c"
    'ԁ' -> "d"
    'è', 'é', 'ê', 'ë', 'е', 'ε' -> "e"
    'н', 'η' -> "h"
    'ì', 'í', 'î', 'ï', 'ı', 'і', 'ι' -> "i"
    'ј' -> "j"
    'к', 'κ' -> "k"
    'ӏ' -> "l"
    'м', 'μ' -> "m"
    'ñ' -> "n"
    'ò', 'ó', 'ô', 'õ', 'ö', 'о', 'ο' -> "o"
    'р', 'ρ' -> "p"
    'ѕ' -> "s"
    'т', 'τ' -> "t"
    'ù', 'ú', 'û', 'ü' -> "u"
    'ν' -> "v"
    'х', 'χ' -> "x"
    'ý', 'ÿ', 'у', 'υ' -> "y"
    'œ' -> "oe"
    'æ' -> "ae"
    else -> c.toString()
  }
}
