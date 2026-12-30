package dev.skymitt.agent.loop

/**
 * The rules of an open conversation, with times in milliseconds. It lasts until
 * the user ends it. Only a very long silence ends it too, so that a forgotten
 * microphone does not stay open.
 */
internal class Talk(
  /** Else it is for one wish, and ends with the answer. */
  val isLasting: Boolean,
  now: Long,
) {
  private var lastSign = now
  private var stoppedAt: Long? = null
  private val drops = ArrayDeque<Long>()

  /** Somebody said or did something. */
  fun sign(now: Long) {
    lastSign = now
  }

  fun isTooQuiet(now: Long) = now - lastSign > if (isLasting) LONG_SILENCE else SHORT_SILENCE

  /** The user pressed stop. */
  fun stopped(now: Long) {
    stoppedAt = now
    sign(now)
  }

  /** Words from before a stop can arrive after it. They must not start anything. */
  fun areNew(now: Long) = stoppedAt.let { it == null || now - it > LATE_WORDS }

  /** How long to wait until the next try, after the connection broke. Null after too many. */
  fun retryIn(now: Long): Long? {
    while (drops.isNotEmpty() && now - drops.first() > MINUTE) drops.removeFirst()
    if (drops.size >= PAUSES.size) return null
    return PAUSES[drops.size].also { drops += now }
  }

  companion object {
    private const val MINUTE = 60_000L
    const val LONG_SILENCE = 5 * MINUTE
    const val SHORT_SILENCE = 15_000L
    const val LATE_WORDS = 1_500L
    private val PAUSES = listOf(200L, 1_000L, 3_000L)
  }
}

/** What the user is saying right now. After a pause, a new sentence begins. */
internal class Sentence {
  private var lastAt = 0L
  var text = ""
    private set

  /** The whole sentence so far. */
  fun add(words: String, now: Long): String {
    if (now - lastAt > PAUSE) text = ""
    text += words
    lastAt = now
    return text
  }

  fun isOver(now: Long) = text.isNotBlank() && now - lastAt > PAUSE

  fun clear() {
    text = ""
  }

  companion object {
    /** The words come in pieces. "Stop" may be the beginning of "Stop the music". */
    const val PAUSE = 1_200L
  }
}

/** What was said last, for the next connection. It is never written to the storage. */
internal class Memory {
  private val turns = ArrayDeque<String>()
  private var lastAt = 0L

  fun add(heard: String, done: List<String>, said: String, now: Long) {
    if (heard.isBlank() && said.isBlank()) return
    if (now - lastAt > LIFETIME) clear()
    lastAt = now
    turns += listOf("User: " to heard, "Done: " to done.joinToString("; "), "You: " to said)
      .filter { it.second.isNotBlank() }
      .joinToString("\n") { (who, words) -> who + words.trim().take(LONGEST) }
    if (turns.size > MOST) turns.removeFirst()
  }

  /** Null if nothing was said lately. */
  fun text(now: Long): String? = if (turns.isEmpty() || now - lastAt > LIFETIME) null else turns.joinToString("\n")

  fun clear() = turns.clear()

  companion object {
    const val MOST = 8
    const val LIFETIME = 10 * 60_000L
    private const val LONGEST = 400
  }
}
