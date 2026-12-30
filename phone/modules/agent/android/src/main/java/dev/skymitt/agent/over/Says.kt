package dev.skymitt.agent.over

import android.content.Context
import dev.skymitt.agent.R
import dev.skymitt.agent.core.Button
import dev.skymitt.agent.core.ScreenView
import dev.skymitt.agent.core.Step
import dev.skymitt.agent.core.Target

/** A step in the words of the user, such as "Opening Clock". */
internal fun Context.says(step: Step, screen: ScreenView): String {
  fun name(target: Target): String = when (target) {
    is Target.Name -> target.name
    is Target.Number -> screen.item(target.number)?.name.orEmpty()
    is Target.Place -> target.label
  }.trim().ifEmpty { getString(R.string.agent_this) }.let(::short)
  return when (step) {
    is Step.Open -> getString(R.string.agent_does_open, step.app)
    is Step.Go -> getString(R.string.agent_does_open, short(step.address.substringAfter("://")))
    is Step.Tap -> getString(if (step.isLong) R.string.agent_does_hold else R.string.agent_does_tap, name(step.target))
    is Step.Write -> getString(R.string.agent_does_write, short(step.text))
    is Step.Type -> getString(R.string.agent_does_write, short(step.text))
    is Step.Press -> getString(
      when (step.button) {
        Button.BACK -> R.string.agent_does_back
        Button.HOME -> R.string.agent_does_home
        Button.RECENTS -> R.string.agent_does_recents
        Button.NOTIFICATIONS -> R.string.agent_does_notifications
        Button.ENTER -> R.string.agent_does_enter
      }
    )
    is Step.Scroll -> getString(R.string.agent_does_scroll)
    is Step.ScrollTo -> getString(R.string.agent_does_find, short(step.name))
    is Step.Swipe -> getString(R.string.agent_does_swipe, name(step.on))
    is Step.Wait -> getString(R.string.agent_does_wait)
    is Step.WaitFor -> getString(R.string.agent_does_wait_for, short(step.text))
  }
}

private fun short(text: String): String {
  val line = text.replace('\n', ' ').trim()
  return if (line.length <= LONGEST) line else line.take(LONGEST - 1).trimEnd() + "…"
}

private const val LONGEST = 36
