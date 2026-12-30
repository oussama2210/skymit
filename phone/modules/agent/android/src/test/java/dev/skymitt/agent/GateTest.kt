package dev.skymitt.agent

import dev.skymitt.agent.core.*
// Kotlin has another Target.
import dev.skymitt.agent.core.Target
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GateTest {
  private val switch = StopSwitch()
  private val run = switch.begin()
  private val gate = Gate(run)

  private fun review(line: String, screen: ScreenView = screen()) = gate.review(Reader.read(line).step, screen, NOW)

  @Test fun ordinaryStepsRunWithoutAQuestion() {
    for (line in listOf("tap Send", "tap Pay now", "tap #2", "open Clock", "write Search = delete all", "press back", "go example.org", "scroll down")) {
      assertTrue(line, review(line) is Verdict.Allowed)
    }
  }

  @Test fun deletingAsks() {
    for (line in listOf("tap Delete", "tap #4", "long-press Supprimer la photo", "tap at 900,900 = trash icon", "swipe left on Delete")) {
      assertTrue(line, review(line) is Verdict.Ask)
    }
  }

  @Test fun aNameInTheListWinsOverWhatTheAiSays() {
    // The AI calls it "Next", but the delete button is there.
    assertTrue(review("tap at 50,440 = Next") is Verdict.Ask)
  }

  @Test fun secretsAreForTheUser() {
    for (line in listOf("write Password = hunter2", "write #6 = 1234", "write Card number = 4242")) {
      val verdict = review(line)
      assertTrue(line, verdict is Verdict.Refused && verdict.isYourTurn)
    }
    val focused = screen(items = listOf(item(1, "Password", Role.FIELD, isPassword = true, isFocused = true)))
    assertTrue(review("type hunter2", focused) is Verdict.Refused)
    // A field without a name can still be a password field.
    val nameless = screen(items = listOf(item(1, "", Role.FIELD, isPassword = true)))
    assertTrue(review("write #1 = x", nameless) is Verdict.Refused)
  }

  @Test fun questionsOfAndroidAreForTheUser() {
    val question = screen(items = listOf(item(1, "Allow")), isSystemQuestion = true)
    assertTrue(review("tap Allow", question) is Verdict.Refused)
    assertTrue(review("press back", question) is Verdict.Allowed)
  }

  @Test fun unclearNamesAreRefused() {
    val two = screen(items = listOf(item(1, "Save"), item(2, "Save")))
    val verdict = review("tap Save", two) as Verdict.Refused
    assertTrue(verdict.why, "#1" in verdict.why && "#2" in verdict.why)
    assertTrue(review("tap Nothing") is Verdict.Refused)
    assertTrue(review("tap #99") is Verdict.Refused)
  }

  @Test fun aPermissionWorksOnce() {
    val permit = (review("tap Send") as Verdict.Allowed).permit
    assertNotNull(permit.use(NOW))
    assertNull(permit.use(NOW))
  }

  @Test fun aPermissionGetsOld() {
    val permit = (review("tap Send") as Verdict.Allowed).permit
    assertNull(permit.use(NOW + Gate.START_WINDOW + 1))
  }

  @Test fun nothingHappensAfterAStop() {
    val permit = (review("tap Send") as Verdict.Allowed).permit
    val question = (review("tap Delete") as Verdict.Ask).question
    assertTrue(switch.stop())
    assertFalse(permit.isLive)
    assertNull(permit.use(NOW))
    assertNull(question.approve(NOW))
    assertTrue(review("tap Send") is Verdict.Refused)
    // Also not in the next task.
    switch.begin()
    assertNull(permit.use(NOW))
  }

  @Test fun aYesCountsOnceAndNotTooLate() {
    val question = (review("tap Delete") as Verdict.Ask).question
    val permit = question.approve(NOW + 1_000)
    assertNotNull(permit!!.use(NOW + 2_000))
    assertNull(question.approve(NOW + 1_000))
    val late = (review("tap Delete") as Verdict.Ask).question
    assertNull(late.approve(NOW + Gate.ANSWER_WINDOW + 1))
  }

  @Test fun anOldTaskCannotEndANewOne() {
    val first = switch.begin()
    val second = switch.begin()
    first.end()
    assertTrue(second.isLive)
    assertFalse(first.isLive)
    assertTrue(switch.isWorking)
  }

  private companion object {
    const val NOW = 1_000_000L
  }
}
