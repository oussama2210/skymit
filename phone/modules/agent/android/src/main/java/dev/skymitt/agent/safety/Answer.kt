package dev.skymitt.agent.safety

/** What the user said after "Are you sure?". Unclear approves nothing. */
internal enum class Answer { YES, NO, UNCLEAR }

internal object Spoken {
  /**
   * Yes only for a short fixed phrase with nothing around it. A bare "yes" is
   * left out on purpose: it is the word most often heard from a video or
   * another person. Any "no" wins.
   */
  fun answer(heard: String): Answer {
    val plain = Letters.simple(heard)
    return when {
      plain.split(' ').any { it in Lists.no } -> Answer.NO
      plain in Lists.yes -> Answer.YES
      else -> Answer.UNCLEAR
    }
  }

  /** Only a plain "stop". "Stop the music" is an order. */
  fun isStop(heard: String) = Letters.simple(heard) in Lists.stop

  /** Such as "goodbye", with nothing around it. The conversation is over. */
  fun isEnd(heard: String) = Letters.simple(heard) in Lists.end
}
