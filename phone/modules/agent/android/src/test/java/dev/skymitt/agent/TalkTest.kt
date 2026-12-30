package dev.skymitt.agent

import dev.skymitt.agent.core.Again
import dev.skymitt.agent.core.Item
import dev.skymitt.agent.core.Reader
import dev.skymitt.agent.core.Role
import dev.skymitt.agent.live.loudness
import dev.skymitt.agent.loop.Memory
import dev.skymitt.agent.loop.Sentence
import dev.skymitt.agent.loop.Talk
import dev.skymitt.agent.over.Flight
import dev.skymitt.agent.over.Spot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TalkTest {
  @Test fun aConversationSurvivesLongPauses() {
    val talk = Talk(isLasting = true, now = 0)
    assertFalse(talk.isTooQuiet(4 * 60_000))
    assertTrue(talk.isTooQuiet(Talk.LONG_SILENCE + 1))
    talk.sign(Talk.LONG_SILENCE)
    assertFalse(talk.isTooQuiet(Talk.LONG_SILENCE + 60_000))
  }

  @Test fun oneWishEndsSooner() = assertTrue(Talk(isLasting = false, now = 0).isTooQuiet(Talk.SHORT_SILENCE + 1))

  @Test fun wordsFromBeforeAStopStartNothing() {
    val talk = Talk(isLasting = true, now = 0)
    assertTrue(talk.areNew(10))
    talk.stopped(1_000)
    assertFalse(talk.areNew(1_000 + Talk.LATE_WORDS))
    assertTrue(talk.areNew(1_001 + Talk.LATE_WORDS))
  }

  @Test fun itReconnectsAFewTimesAndThenSaysSo() {
    val talk = Talk(isLasting = true, now = 0)
    val pauses = List(4) { talk.retryIn(100L * it) }
    assertEquals(listOf(true, true, true, false), pauses.map { it != null })
    // A minute later it may try again.
    assertTrue(talk.retryIn(61_000) != null)
  }

  @Test fun aSentenceGrowsUntilAPause() {
    val sentence = Sentence()
    assertEquals("Stop", sentence.add("Stop", 1_000))
    assertFalse(sentence.isOver(1_100))
    assertEquals("Stop the music", sentence.add(" the music", 1_500))
    assertTrue(sentence.isOver(1_501 + Sentence.PAUSE))
    assertEquals("Thanks", sentence.add("Thanks", 9_000))
  }

  @Test fun itRemembersTheLastTurnsForAWhile() {
    val memory = Memory()
    assertNull(memory.text(0))
    for (i in 1..Memory.MOST + 2) memory.add("wish $i", listOf("Opening Clock"), "done $i", 1_000)
    val text = memory.text(2_000)!!
    assertFalse("wish 2\n" in text)
    assertTrue("User: wish 10\nDone: Opening Clock\nYou: done 10" in text)
    assertNull(memory.text(1_001 + Memory.LIFETIME))
  }
}

class LoudnessTest {
  /** A tone of 16 bits, as loud as `top`. */
  private fun tone(top: Int) = ByteArray(1280) { i ->
    val value = if (i / 2 % 2 == 0) top else -top
    (if (i % 2 == 0) value else value shr 8).toByte()
  }

  private fun loudness(top: Int) = loudness(tone(top), 0, 1280)

  @Test fun itGoesFromSilenceToShouting() {
    assertEquals(0f, loudness(0), 0f)
    assertEquals(1f, loudness(30_000), 0f)
    assertTrue(loudness(300) in 0.2f..0.5f)
    assertTrue(loudness(3_000) > loudness(300))
  }
}

class AgainTest {
  private val screen = screen(listOf(item(1, "Alarm"), item(2, "Name", Role.FIELD), item(3, "More"), item(4, "More"), item(5, "")))

  private fun again(step: String, item: Item?) = Again.text(Reader.read(step), item, screen)

  @Test fun numbersBecomeNames() {
    assertEquals("tap “Alarm”", again("tap #1", screen.item(1)))
    assertEquals("long-press “Alarm” -> see “Saved”", again("long-press #1 -> see Saved", screen.item(1)))
    assertEquals("write “Name” = Wake up", again("write #2 = Wake up", screen.item(2)))
    assertEquals("swipe left on “Alarm”", again("swipe left on Alarm", screen.item(1)))
    assertEquals("open Clock", again("open Clock", null))
    assertEquals("scroll down 2", again("scroll down 2", null))
  }

  @Test fun whatHasNoClearNameCannotBeKept() {
    assertNull(again("tap #3", screen.item(3)))
    assertNull(again("tap #5", screen.item(5)))
    assertNull(again("tap at 500,300 = Play", screen.item(1)))
  }

  /** What is kept has to be read again. */
  @Test fun itReadsWhatItWrites() {
    for (step in listOf("tap #1", "write #2 = a = b", "swipe up on #1", "scroll down 3 in #1", "wait for Done", "press back")) {
      val number = Regex("#(\\d)").find(step)?.groupValues?.get(1)?.toInt()
      val text = again(step, number?.let(screen::item))!!
      assertFalse('#' in text)
      assertEquals(text, again(text, number?.let(screen::item)))
    }
  }
}

class FlightTest {
  private val flight = Flight(Spot(0f, 500f), Spot(600f, 500f), start = 1_000)

  @Test fun itStartsAndEndsAtTheRightPlaces() {
    assertEquals(Spot(0f, 500f), flight.head(1_000))
    assertEquals(Spot(600f, 500f), flight.head(1_000 + flight.time.toLong() + 1))
    assertTrue(flight.hasArrived(1_000 + flight.time.toLong() + 1))
  }

  @Test fun itGoesOverTheTopBothWays() {
    val back = Flight(Spot(600f, 500f), Spot(0f, 500f), start = 1_000)
    for (one in listOf(flight, back)) assertTrue(one.head(1_000 + one.time.toLong() / 2).y < 500)
  }

  @Test fun theTailFollowsAndGoesAway() {
    assertTrue(flight.tail(1_100).isNotEmpty())
    assertTrue(flight.tail(1_000 + flight.time.toLong() + Flight.DOTS * Flight.DOT + 5).isEmpty())
  }

  @Test fun noWayIsHarmless() {
    val head = Flight(Spot(5f, 5f), Spot(5f, 5f), 0).head(50)
    assertEquals(5f, head.x, 0.001f)
    assertEquals(5f, head.y, 0.001f)
  }
}
