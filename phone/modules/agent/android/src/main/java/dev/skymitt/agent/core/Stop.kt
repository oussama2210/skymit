package dev.skymitt.agent.core

import java.util.concurrent.atomic.AtomicLong

/**
 * Stops a task from any thread, at once. The number is odd while a task runs and
 * even while nothing does. Every permission carries the number of its task, so
 * nothing that was allowed before a stop can still happen after it.
 */
internal class StopSwitch {
  private val epoch = AtomicLong(0)

  val isWorking get() = epoch.get() % 2 == 1L

  /** Begins a task and ends the one before. */
  fun begin(): Run = Run(this, epoch.updateAndGet { it + if (it % 2 == 0L) 1 else 2 })

  /** True if a task was running. */
  fun stop(): Boolean = epoch.getAndUpdate { if (it % 2 == 1L) it + 1 else it } % 2 == 1L

  internal fun isLive(of: Long) = epoch.get() == of

  internal fun end(of: Long) = epoch.compareAndSet(of, of + 1)
}

/** One task, from the wish of the user until it ends. */
internal class Run internal constructor(private val switch: StopSwitch, private val number: Long) {
  val isLive get() = switch.isLive(number)

  /** Does nothing if it was stopped already or a newer task runs. */
  fun end() {
    switch.end(number)
  }
}
