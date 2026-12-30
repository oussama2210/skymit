package dev.skymitt.agent

import dev.skymitt.agent.core.*
// Kotlin has another Target.
import dev.skymitt.agent.core.Target
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class StepTest {
  @Test fun readsEveryStep() {
    val lines = mapOf(
      "open Clock" to Step.Open("Clock"),
      "go wikipedia.org" to Step.Go("https://wikipedia.org"),
      "go http://example.org/a?b=c" to Step.Go("http://example.org/a?b=c"),
      "tap Save" to Step.Tap(Target.Name("Save")),
      "tap “Save as”" to Step.Tap(Target.Name("Save as")),
      "tap #12" to Step.Tap(Target.Number(12)),
      "tap at 500,300 = Play" to Step.Tap(Target.Place(500, 300, "Play")),
      "long-press Photo" to Step.Tap(Target.Name("Photo"), isLong = true),
      "write Search = a = b" to Step.Write(Target.Name("Search"), "a = b"),
      "type hello world" to Step.Type("hello world"),
      "press Back" to Step.Press(Button.BACK),
      "scroll down" to Step.Scroll(Way.DOWN),
      "scroll up 3 in Results" to Step.Scroll(Way.UP, 3, Target.Name("Results")),
      "scroll to History" to Step.ScrollTo("History"),
      "swipe left on Mail" to Step.Swipe(Way.LEFT, Target.Name("Mail")),
      "wait 0.5" to Step.Wait(0.5),
      "wait 500" to Step.Wait(10.0),
      "wait for Done" to Step.WaitFor("Done"),
    )
    for ((line, step) in lines) assertEquals(line, step, Reader.read(line).step)
  }

  @Test fun readsWhatIsExpected() {
    assertEquals(Line(Step.Tap(Target.Name("Save")), Expect.See("Saved"), "tap Save -> see Saved"), Reader.read("tap Save -> see Saved"))
    assertEquals(Expect.Gone("Cancel"), Reader.read("tap OK -> gone Cancel").expect)
    // An arrow can be a part of the text.
    assertEquals(Step.Type("a -> b"), Reader.read("type a -> b").step)
  }

  @Test fun refusesTheRest() {
    for (line in listOf(
      "", "dance", "tap", "tap at 500,300", "tap at 1500,3 = X", "write Search", "press f5", "scroll sideways",
      "go intent://x#Intent;end", "go file:///sdcard/a", "go tel:123", "go javascript:alert(1)", "swipe left",
    )) assertThrows(line, BadStep::class.java) { Reader.read(line) }
  }
}

class CheckTest {
  @Test fun aChangeIsNoProof() {
    val before = screen()
    val after = screen(items = listOf(item(1, "Send"), item(8, "Sent")))
    assertEquals(Outcome.UNSURE, Check.outcome(Reader.read("tap Send"), before, after))
    assertEquals(Outcome.CONFIRMED, Check.outcome(Reader.read("tap Send -> see Sent"), before, after))
    assertEquals(Outcome.FAILED, Check.outcome(Reader.read("tap Send -> see Failed"), before, after))
    assertEquals(Outcome.CONFIRMED, Check.outcome(Reader.read("tap Pay now -> gone Pay now"), before, after))
  }

  @Test fun typedTextHasToBeThere() {
    val full = screen(items = listOf(item(3, "Search", Role.FIELD, value = "Flights to Rome")))
    assertEquals(Outcome.CONFIRMED, Check.outcome(Reader.read("write Search = flights"), screen(), full))
    assertEquals(Outcome.UNSURE, Check.outcome(Reader.read("write Search = flights"), screen(), screen()))
  }

  @Test fun tellsOnlyWhatChanged() {
    val before = screen()
    val after = screen(items = before.items.drop(1) + item(8, "New"))
    val text = Check.changes(before, after)
    assertTrue(text, "+ #8 button “New”" in text && "gone: #1" in text && "Pay now" !in text)
    assertTrue(Check.changes(before, before).startsWith("Nothing"))
    // In another app everything is new.
    assertTrue("Pay now" in Check.changes(before, screen(app = "other.app")))
  }
}
