package dev.skymitt.agent.loop

import java.util.concurrent.CopyOnWriteArraySet

internal enum class Phase(val word: String) {
  OFF("off"), READY("ready"), CONNECTING("connecting"), LISTENING("listening"), THINKING("thinking"),
  WORKING("working"), SPEAKING("speaking"), ASKING("asking"), YOUR_TURN("yourTurn"), PROBLEM("problem");

  /** Something runs that the user can stop. */
  val isBusy get() = this != OFF && this != READY && this != PROBLEM
}

internal enum class Mark(val word: String) { RUNNING("running"), DONE("done"), UNSURE("unsure"), FAILED("failed") }

/** What the cloud and the screens of the app show. It never has the key in it. */
internal data class State(
  val phase: Phase = Phase.OFF,
  /** The current step, a question or a problem, in one line. */
  val line: String = "",
  val heard: String = "",
  val said: String = "",
  val steps: List<Pair<String, Mark>> = emptyList(),
  /** A conversation is open. It goes on until the user ends it. */
  val isTalk: Boolean = false,
  /** Another app plays something, so nothing that the microphone hears is sent. */
  val isHeld: Boolean = false,
  /** The last task can be kept, to do it again without the AI. */
  val canKeep: Boolean = false,
)

/** One place that knows the state, for everybody who shows it. */
internal object Hub {
  @Volatile
  var state = State()
    private set

  /** How loud the user or the AI speaks right now, from 0 to 1. Only for the picture. */
  @Volatile
  var level = 0f

  private val listeners = CopyOnWriteArraySet<(State) -> Unit>()

  @Synchronized
  fun change(change: (State) -> State) {
    val next = change(state)
    if (next == state) return
    state = next
    listeners.forEach { it(next) }
  }

  fun listen(listener: (State) -> Unit) = listeners.add(listener)

  fun forget(listener: (State) -> Unit) = listeners.remove(listener)
}
