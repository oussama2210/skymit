package dev.skymitt.agent.core

import dev.skymitt.agent.safety.Words

/**
 * The permission for one step. Only the gate makes one, and it works once, for a
 * short time, and only until the user stops the task.
 */
internal sealed interface Permit {
  /** The thing that the gate has judged. Compare it with the screen right before acting. */
  val item: Item?

  /** Gives the step once. Null if the task was stopped, or the permission is used or too old. */
  fun use(now: Long): Step?

  /** Ask this before every single touch. */
  val isLive: Boolean
}

/** Waits for the answer of the user. */
internal sealed interface Question {
  /** What would be deleted, for the screen. Never read aloud. */
  val about: String

  /** Call it only for a real answer: a tap on "Yes", or the spoken phrase. */
  fun approve(now: Long): Permit?
}

internal sealed interface Verdict {
  data class Allowed(val permit: Permit) : Verdict
  data class Ask(val question: Question) : Verdict

  /** With `isYourTurn`, the user does it alone, such as typing a password. */
  data class Refused(val why: String, val isYourTurn: Boolean = false) : Verdict
}

/** The only place that decides if a step may happen. One gate serves one task. Times are in milliseconds. */
internal class Gate(private val run: Run) {
  fun review(step: Step, screen: ScreenView, now: Long): Verdict {
    if (!run.isLive) return Verdict.Refused("the task was stopped")
    // Opening something else or going back is the way out.
    val isTouch = step !is Step.Open && step !is Step.Press && step !is Step.Wait && step !is Step.WaitFor
    if (screen.isSystemQuestion && isTouch) {
      return Verdict.Refused("Android asks the user something here. Only the user answers that", isYourTurn = true)
    }

    val target = target(step)
    var item: Item? = null
    if (target is Target.Place) {
      item = screen.at(target.x * screen.width / 1000, target.y * screen.height / 1000)
    } else if (target != null) {
      when (val found = Find.one(target, screen)) {
        is Find.Found.One -> item = found.item
        is Find.Found.Problem -> return Verdict.Refused(found.why)
      }
    } else if (step is Step.Type || step == Step.Press(Button.ENTER)) {
      item = screen.focused
    }
    if (item != null && !item.isEnabled) return Verdict.Refused("#${item.number} cannot be used right now")

    val writes = step is Step.Write || step is Step.Type
    val isSecret = item != null && (item.isPassword || (item.role == Role.FIELD && Words.isSecretField(item.name)))
    if (writes && isSecret) {
      return Verdict.Refused("this field is for a password or a bank card. The user types that alone", isYourTurn = true)
    }

    val permit = Grant(run, step, item, now + START_WINDOW)
    val names = listOfNotNull(item?.name, (target as? Target.Place)?.label, (step as? Step.Open)?.app)
    val isField = item?.role == Role.FIELD
    val doomed = names.firstOrNull { !isField && Words.deletes(it) }
    val canDelete = step is Step.Tap || step is Step.Swipe || step is Step.Open
    // What the AI says about a place can only add a question.
    return if (canDelete && doomed != null) Verdict.Ask(Pending(permit, doomed, now + ANSWER_WINDOW)) else Verdict.Allowed(permit)
  }

  private fun target(step: Step): Target? = when (step) {
    is Step.Tap -> step.target
    is Step.Write -> step.target
    is Step.Scroll -> step.inside
    is Step.Swipe -> step.on
    is Step.Open, is Step.Go, is Step.Type, is Step.Press, is Step.ScrollTo, is Step.Wait, is Step.WaitFor -> null
  }

  private class Grant(
    val run: Run,
    private val step: Step,
    override val item: Item?,
    private val startBefore: Long,
  ) : Permit {
    private var isUsed = false

    override val isLive get() = run.isLive

    @Synchronized
    override fun use(now: Long): Step? {
      if (isUsed || !run.isLive || now > startBefore) return null
      isUsed = true
      return step
    }

    fun later(startBefore: Long) = Grant(run, step, item, startBefore)
  }

  private class Pending(
    private val grant: Grant,
    override val about: String,
    private val answerBefore: Long,
  ) : Question {
    private var isAnswered = false

    @Synchronized
    override fun approve(now: Long): Permit? {
      if (isAnswered || !grant.isLive || now > answerBefore) return null
      isAnswered = true
      return grant.later(now + START_WINDOW)
    }
  }

  companion object {
    /** No answer in this time means no. */
    const val ANSWER_WINDOW = 30_000L

    /** A permission that waits longer than this is worth nothing. */
    const val START_WINDOW = 5_000L
  }
}
