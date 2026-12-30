package dev.skymitt.agent.loop

import android.os.SystemClock
import dev.skymitt.agent.R
import dev.skymitt.agent.core.Again
import dev.skymitt.agent.core.BadStep
import dev.skymitt.agent.core.Check
import dev.skymitt.agent.core.Find
import dev.skymitt.agent.core.Gate
import dev.skymitt.agent.core.Kept
import dev.skymitt.agent.core.Line
import dev.skymitt.agent.core.Outcome
import dev.skymitt.agent.core.Permit
import dev.skymitt.agent.core.Reader
import dev.skymitt.agent.core.Run
import dev.skymitt.agent.core.ScreenView
import dev.skymitt.agent.core.Step
import dev.skymitt.agent.core.StopSwitch
import dev.skymitt.agent.core.Target
import dev.skymitt.agent.core.Verdict
import dev.skymitt.agent.eyes.Eyes
import dev.skymitt.agent.hands.CannotDo
import dev.skymitt.agent.hands.Hands
import dev.skymitt.agent.keys.Mode
import dev.skymitt.agent.keys.Settings
import dev.skymitt.agent.live.Live
import dev.skymitt.agent.live.LiveEvent
import dev.skymitt.agent.live.LiveProblem
import dev.skymitt.agent.live.Microphone
import dev.skymitt.agent.live.Quiet
import dev.skymitt.agent.live.Speaker
import dev.skymitt.agent.live.loudness
import dev.skymitt.agent.over.Overlay
import dev.skymitt.agent.over.says
import dev.skymitt.agent.safety.Spoken
import dev.skymitt.agent.service.AgentService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.util.concurrent.Executors

/**
 * Puts it together: voice in, steps out, one after the other. All of it runs on
 * one thread of its own. Only [stop], [endTalk] and [end] may come from
 * anywhere, at any time.
 */
internal class Conductor(private val service: AgentService) {
  private val thread = Executors.newSingleThreadExecutor { Thread(it, "agent") }.asCoroutineDispatcher()
  private val scope = CoroutineScope(SupervisorJob() + thread)
  private val client = Live.client()
  private val settings = Settings(service)
  private val switch = StopSwitch()

  private val eyes = Eyes(service)
  private val overlay = Overlay(service, onCloud = ::tapped, onButton = ::pressed)
  private val hands = Hands(service, eyes, overlay)
  private val speaker = Speaker { if (Hub.state.phase != Phase.LISTENING) Hub.level = it }
  private val quiet = Quiet(service)
  private val microphone = Microphone { sound, length ->
    val state = Hub.state
    // It must not hear itself or a video. And a yes to deleting is a tap, not a word from the room.
    if (!speaker.isSpeaking && state.phase != Phase.ASKING && !state.isHeld) {
      if (state.phase == Phase.LISTENING) Hub.level = loudness(sound, 0, length)
      live?.hear(sound, length)
    }
  }

  @Volatile private var live: Live? = null
  private var mode = Mode.DO
  private var talks = true

  @Volatile private var run: Run? = null
  private var work: Job? = null
  private val calls = ArrayDeque<LiveEvent.Call>()

  /** Null if the microphone has no reason to be open. */
  @Volatile
  private var talk: Talk? = null
    set(value) {
      field = value
      Hub.change { it.copy(isTalk = value?.isLasting == true, isHeld = false) }
    }

  private val sentence = Sentence()
  private val memory = Memory()

  /** What the user says while it works. */
  private var remark = ""

  /** The AI has said everything about this wish. */
  private var isAnswered = false

  /** The user has said goodbye. */
  private var isLast = false

  /** The last answer stays on the screen until something new comes. */
  private var isNextTurn = false

  /** What the AI knows about the screen. */
  private var known: ScreenView? = null

  /** The steps of this wish, written so that they work again. Null in it if one cannot. */
  private val record = ArrayList<String?>()
  private var kept: Kept? = null

  private var watching: Job? = null
  private var phaseSince = 0L
  private var lastVoice = 0L
  private var lastResult = 0L
  private var deafSince = 0L

  // ---- From outside

  fun begin() {
    overlay.show()
    if (Hub.state.phase == Phase.OFF) become(Phase.READY)
  }

  /** Ends everything, also the connection. */
  fun end() {
    halt()
    talk = null
    microphone.close()
    overlay.hide()
    Hub.change { State() }
    scope.launch {
      dropWork()
      hangUp()
      memory.clear()
      closeTalk()
      Hub.change { State() }
    }
  }

  fun close() {
    end()
    scope.launch {
      speaker.close()
      eyes.close()
      client.dispatcher.executorService.shutdown()
      scope.cancel()
      thread.close()
    }
  }

  /**
   * Ends the task at once, from any thread. The first line of [halt] is what
   * counts: after it no permission is worth anything, so nothing else touches
   * the screen. An open conversation goes on, and waits for the next wish.
   */
  fun stop() {
    val wasWorking = halt()
    scope.launch { afterStop(wasWorking, isPressed = true) }
  }

  /** Ends the task and the conversation, and closes the microphone. */
  fun endTalk(why: Int? = null) {
    halt()
    talk = null
    microphone.close()
    scope.launch {
      dropWork()
      closeTalk()
      if (Hub.state.phase != Phase.OFF) become(Phase.READY, why?.let(::text).orEmpty())
    }
  }

  /** Opens a conversation. It goes on until the user ends it. */
  fun listen() {
    scope.launch {
      if (Hub.state.phase == Phase.OFF) return@launch
      newWish()
      if (!reach()) return@launch
      if (!microphone.open()) return@launch problem(text(R.string.agent_no_microphone))
      quiet.ask()
      talk = Talk(settings.talks, now())
      become(Phase.LISTENING)
      // It gets the screen while the user still speaks, which saves a round.
      live?.say(screenNow(), isOver = false)
      watch()
    }
  }

  fun ask(wish: String) {
    scope.launch {
      if (Hub.state.phase == Phase.OFF) return@launch
      newWish()
      Hub.change { it.copy(heard = wish) }
      if (!reach()) return@launch
      become(Phase.THINKING)
      live?.say("${screenNow()}\n\nThe user writes: $wish")
      watch()
    }
  }

  /** Keeps the last task, so that it can be done again without the AI. */
  fun keep() {
    scope.launch {
      settings.keep(kept ?: return@launch)
      kept = null
      Hub.change { it.copy(canKeep = false) }
    }
  }

  /** Does a kept task once more. The gate judges every step again. */
  fun again(name: String) {
    scope.launch {
      if (Hub.state.phase == Phase.OFF) return@launch
      val task = settings.kept.firstOrNull { it.name == name } ?: return@launch
      newWish()
      // The AI has its instructions for the old one.
      if (mode != settings.mode) hangUp()
      mode = settings.mode
      Hub.change { it.copy(heard = name) }
      become(Phase.WORKING)
      work = scope.launch { repeat(task) }
      watch()
    }
  }

  // ---- The cloud

  private fun tapped() {
    val state = Hub.state
    when {
      state.phase == Phase.READY || state.phase == Phase.PROBLEM -> listen()
      state.isHeld -> scope.launch {
        quiet.ask()
        talk?.sign(now())
        Hub.change { it.copy(isHeld = false) }
      }
      // A tap by mistake must not end the conversation. The button does that.
      state.phase == Phase.LISTENING || state.phase == Phase.OFF -> {}
      else -> stop()
    }
  }

  private fun pressed() {
    when (Hub.state.phase) {
      Phase.OFF -> {}
      Phase.READY, Phase.PROBLEM -> scope.launch { if (!Hub.state.phase.isBusy) become(Phase.READY) }
      Phase.LISTENING, Phase.CONNECTING -> endTalk()
      else -> stop()
    }
  }

  // ---- Stopping

  /** True if a task was running. */
  private fun halt(): Boolean {
    val wasWorking = switch.stop()
    speaker.stop()
    overlay.answer(false)
    return wasWorking
  }

  /** Everything of the last wish. After a stop, also a wish that was just about to begin. */
  private fun dropWork() {
    switch.stop()
    work?.cancel()
    work = null
    // Without an answer, the AI would wait for one.
    calls.forEach { live?.answer(it, Hands.STOPPED, isQuiet = true) }
    calls.clear()
    remark = ""
    isAnswered = false
  }

  private fun afterStop(wasWorking: Boolean, isPressed: Boolean) {
    if (Hub.state.phase == Phase.OFF) return
    dropWork()
    sentence.clear()
    record.clear()
    val words = if (wasWorking) text(R.string.agent_stopped) else ""
    val talk = talk
    if (talk?.isLasting != true) {
      closeTalk()
      return become(Phase.READY, words)
    }
    if (isPressed) talk.stopped(now()) else talk.sign(now())
    // This also ends what it is just about to say.
    if (wasWorking) live?.say("The user stopped you. Do nothing, and wait for the next wish.", isOver = false)
    isNextTurn = true
    Hub.change { it.copy(heard = "") }
    become(Phase.LISTENING, words)
  }

  private fun closeTalk() {
    talk = null
    if (microphone.isOpen) live?.endOfSound()
    microphone.close()
    quiet.giveBack()
    sentence.clear()
    isLast = false
    Hub.level = 0f
  }

  // ---- One wish

  private fun newWish() {
    dropWork()
    sentence.clear()
    record.clear()
    kept = null
    isNextTurn = false
    isLast = false
    speaker.stop()
    run = switch.begin()
    Hub.change { it.copy(line = "", heard = "", said = "", steps = emptyList(), canKeep = false) }
  }

  /** False if there is no way to reach the AI. */
  private fun reach(): Boolean {
    val old = live
    val isGood = old != null && !old.isGone && !old.isWorn && mode == settings.mode && talks == settings.talks
    if (isGood) return true
    become(Phase.CONNECTING)
    return connect()
  }

  private fun connect(): Boolean {
    hangUp()
    val key = settings.key()
    if (key == null) {
      problem(text(R.string.agent_no_key))
      return false
    }
    mode = settings.mode
    talks = settings.talks
    live = Live(client, key, Prompt.of(mode, talks)) { from, event -> scope.launch { if (from === live) note(event) } }
    // For the user it is still the same conversation.
    memory.text(now())?.let { live?.say("This is what was said a moment ago:\n$it", isOver = false) }
    return true
  }

  private fun hangUp() {
    live?.close()
    live = null
    known = null
  }

  private fun screenNow(): String {
    val screen = eyes.look()
    known = screen
    return "On the screen now, ${screen.appName}:\n${Check.list(screen)}"
  }

  /** The answer is complete. A conversation goes on, and everything else rests. */
  private fun nextTurn(line: String = "") {
    val state = Hub.state
    memory.add(state.heard, state.steps.filter { it.second != Mark.FAILED }.map { it.first }, state.said, now())
    kept = if (record.size < 2 || record.any { it == null } || state.heard.isBlank()) null
      else Kept(state.heard.trim().take(LONGEST_NAME), record.filterNotNull())
    record.clear()
    remark = ""
    isAnswered = false
    val talk = talk
    if (talk?.isLasting != true || isLast) {
      run?.end()
      closeTalk()
      Hub.change { it.copy(canKeep = kept != null) }
      return become(Phase.READY, line)
    }
    // Permissions of the last wish are worth nothing for the next one.
    run = switch.begin()
    isNextTurn = true
    talk.sign(now())
    quiet.giveBack()
    if (live?.isWorn == true && connect()) live?.say(screenNow(), isOver = false)
    if (Hub.state.phase == Phase.PROBLEM) return
    Hub.change { it.copy(heard = "", canKeep = kept != null) }
    become(Phase.LISTENING, line)
  }

  /** The first sign of a new wish makes room for it. */
  private fun makeRoom() {
    if (!isNextTurn) return
    isNextTurn = false
    kept = null
    record.clear()
    Hub.change { it.copy(line = "", said = "", steps = emptyList(), canKeep = false) }
  }

  // ---- Looking after it

  /** Runs as long as something goes on. All times and limits are here. */
  private fun watch() {
    if (watching?.isActive == true) return
    watching = scope.launch {
      while (Hub.state.phase.isBusy) {
        delay(TICK)
        lookAfter()
      }
    }
  }

  private fun lookAfter() {
    val now = now()
    val phase = Hub.state.phase
    talk?.let { if (!keepHearing(now)) return }
    if (work?.isActive == true) return
    when (phase) {
      Phase.LISTENING -> talk?.let { lookAfterTalk(it, now) } ?: nextTurn()
      Phase.CONNECTING, Phase.THINKING, Phase.SPEAKING, Phase.WORKING -> when {
        speaker.isSpeaking -> {}
        isAnswered -> nextTurn()
        // The end of an answer can get lost.
        phase == Phase.SPEAKING -> if (now - lastVoice > LOST) nextTurn()
        now - phaseSince > ANSWER_LIMIT -> nextTurn(text(R.string.agent_no_answer))
      }
      else -> {}
    }
  }

  private fun lookAfterTalk(talk: Talk, now: Long) {
    if (sentence.isOver(now)) {
      if (endsHere()) return
      sentence.clear()
      return become(Phase.THINKING)
    }
    val isHeld = !quiet.isOurs && sentence.text.isBlank() && quiet.othersPlay
    if (isHeld != Hub.state.isHeld) {
      Hub.level = 0f
      Hub.change { it.copy(isHeld = isHeld) }
    }
    if (!talk.isTooQuiet(now)) return
    if (talk.isLasting) endTalk(R.string.agent_too_quiet) else nextTurn()
  }

  /** The user can end the conversation with words too. After "goodbye" it still answers. */
  private fun endsHere(): Boolean {
    if (Spoken.isStop(sentence.text)) {
      endTalk()
      return true
    }
    if (Spoken.isEnd(sentence.text)) isLast = true
    return false
  }

  /** Android can take the microphone away. Then we ask for it again. */
  private fun keepHearing(now: Long): Boolean {
    if (microphone.isOpen || microphone.open()) {
      deafSince = 0
      return true
    }
    if (deafSince == 0L) deafSince = now
    if (now - deafSince < DEAF_LIMIT) return true
    deafSince = 0
    endTalk(R.string.agent_no_microphone)
    return false
  }

  // ---- What comes from the AI

  private fun note(event: LiveEvent) {
    val isLive = run?.isLive == true
    when (event) {
      LiveEvent.Ready -> if (Hub.state.phase == Phase.CONNECTING) {
        become(if (talk != null && Hub.state.heard.isBlank()) Phase.LISTENING else Phase.THINKING)
      }
      is LiveEvent.Heard -> heard(event.words)
      is LiveEvent.Said -> if (isLive) {
        makeRoom()
        Hub.change { it.copy(said = it.said + event.words) }
      }
      is LiveEvent.Voice -> if (isLive) {
        if (Hub.state.phase == Phase.LISTENING && endsHere()) return
        makeRoom()
        isAnswered = false
        lastVoice = now()
        answered()
        speaker.play(event.sound)
        if (work?.isActive != true) become(Phase.SPEAKING)
      }
      is LiveEvent.Call -> if (isLive || talk?.isLasting != true) take(event) else scope.launch {
        // The words of the user can arrive a little later than what the AI makes of them.
        val end = now() + WORDS_LIMIT
        while (run?.isLive != true && now() < end) delay(50)
        take(event)
      }
      is LiveEvent.Cancelled -> calls.removeAll { it.id in event.ids }
      // Our own answer to a tool interrupts it too. Then it may finish its words.
      LiveEvent.Interrupted -> if (now() - lastResult > OWN_INTERRUPTION) speaker.stop()
      LiveEvent.TurnOver -> if (isLive && calls.isEmpty() && work?.isActive != true && Hub.state.phase != Phase.LISTENING) {
        isAnswered = talk?.isLasting == true || Hub.state.said.isNotBlank()
      }
      is LiveEvent.Gone -> gone(event)
    }
  }

  private fun heard(words: String) {
    val talk = talk ?: return
    val now = now()
    val isWorking = work?.isActive == true
    talk.sign(now)
    val text = sentence.add(words, now)
    // At once, before the sentence is over. While it only listens, "stop" may still become "stop the music".
    if (Spoken.isStop(text) && Hub.state.phase != Phase.LISTENING) return afterStop(halt(), isPressed = false)
    if (run?.isLive != true) {
      if (!talk.areNew(now)) return sentence.clear()
      run = switch.begin()
    }
    makeRoom()
    if (isWorking) {
      remark += words
    } else {
      Hub.change { it.copy(heard = it.heard + words) }
      if (Hub.state.phase == Phase.THINKING) become(Phase.LISTENING)
    }
  }

  /** For one wish only, the microphone closes as soon as the answer comes. */
  private fun answered() {
    if (talk?.isLasting == false) closeTalk()
  }

  private fun take(call: LiveEvent.Call) {
    if (run?.isLive != true) {
      live?.answer(call, Hands.STOPPED, isQuiet = true)
      return
    }
    if (Hub.state.phase == Phase.LISTENING && endsHere()) return
    makeRoom()
    isAnswered = false
    answered()
    if (remark.isNotBlank()) changeWish()
    calls += call
    if (work?.isActive != true) work = scope.launch { workOnCalls() }
  }

  /**
   * The user has said something else in the middle of the work, and the AI has a
   * new plan. A new task number makes every old permission worthless at once.
   */
  private fun changeWish() {
    run = switch.begin()
    work?.cancel()
    work = null
    calls.forEach { live?.answer(it, "The user has said something new. This is over.", isQuiet = true) }
    calls.clear()
    record.clear()
    Hub.change { it.copy(heard = remark, steps = emptyList()) }
    remark = ""
  }

  private fun gone(event: LiveEvent.Gone) {
    val wasNeeded = run?.isLive == true || talk != null
    live = null
    known = null
    val talk = talk
    val canRetry = event.why == LiveProblem.ENDED || event.why == LiveProblem.NO_CONNECTION
    val pause = if (talk?.isLasting == true && canRetry) talk.retryIn(now()) else null
    if (pause != null) return tryAgain(pause)
    // A connection that nobody uses is closed after a while. That is no problem.
    if (!wasNeeded && event.why != LiveProblem.WRONG_KEY) return
    halt()
    dropWork()
    problem(words(event))
  }

  /** The conversation goes on over a new connection. */
  private fun tryAgain(pause: Long) {
    val same = talk
    val phase = Hub.state.phase
    val isUnfinished = Hub.state.heard.isNotBlank() && phase != Phase.LISTENING && phase != Phase.SPEAKING
    run = switch.begin()
    overlay.answer(false)
    work?.cancel()
    work = null
    calls.clear()
    isAnswered = false
    if (!isUnfinished) Hub.change { it.copy(heard = "") }
    become(Phase.CONNECTING, text(R.string.agent_reconnecting))
    scope.launch {
      delay(pause)
      if (talk !== same || Hub.state.phase != Phase.CONNECTING || !connect()) return@launch
      val screen = screenNow()
      if (isUnfinished) {
        live?.say(
          "$screen\n\nThe connection broke in the middle. The user wants: ${Hub.state.heard}\n" +
            "Go on from what the screen shows now, and repeat nothing that is done."
        )
      } else {
        live?.say(screen, isOver = false)
      }
    }
  }

  private fun words(gone: LiveEvent.Gone) = when (gone.why) {
    LiveProblem.NO_CONNECTION -> text(R.string.agent_no_connection)
    LiveProblem.WRONG_KEY -> text(R.string.agent_wrong_key)
    LiveProblem.NO_QUOTA -> text(R.string.agent_no_quota)
    LiveProblem.ENDED -> text(R.string.agent_ended)
    LiveProblem.REFUSED -> text(R.string.agent_refused) + gone.says
  }

  // ---- Steps

  private suspend fun workOnCalls() {
    while (true) {
      val call = calls.firstOrNull() ?: return
      val task = run?.takeIf { it.isLive } ?: return
      var picture: ByteArray? = null
      val result = when (call.name) {
        "do" -> doSteps(task, call.args)
        "look" -> {
          become(Phase.WORKING, text(R.string.agent_looking))
          val wantsPicture = call.args.optBoolean("picture")
          if (wantsPicture) picture = overlay.hidden { eyes.picture() }
          screenNow() + if (wantsPicture && picture == null) "\n(This app allows no picture.)" else ""
        }
        else -> "There is no tool ${call.name}."
      }
      if (!task.isLive) return
      calls.remove(call)
      become(Phase.THINKING)
      lastResult = now()
      live?.answer(call, result, picture)
    }
  }

  private suspend fun doSteps(task: Run, args: JSONObject): String {
    val written = args.optJSONArray("steps") ?: return "steps is missing."
    val lines = try {
      // All of them first, so that half a plan never runs.
      List(minOf(written.length(), MOST_STEPS)) { Reader.read(written.getString(it)) }
    } catch (bad: BadStep) {
      return "Nothing was done. ${bad.message}"
    }
    val before = known
    val gate = Gate(task)
    val notes = ArrayList<String>()
    for (line in lines) {
      val note = doStep(task, gate, line)
      if (!task.isLive) return Hands.STOPPED
      if (note != null) notes += note
      if (note != null && note.startsWith(FAILED)) break
    }
    val after = eyes.look()
    known = after
    return (notes + Check.changes(before, after)).joinToString("\n")
  }

  /** Null if it is proven. Else what the AI should know. */
  private suspend fun doStep(task: Run, gate: Gate, line: Line): String? {
    val before = eyes.look()
    val words = service.says(line.step, before)
    mark(words, Mark.RUNNING)
    become(Phase.WORKING, words)
    val permit = when (val verdict = gate.review(line.step, before, now())) {
      is Verdict.Allowed -> verdict.permit
      is Verdict.Ask -> {
        // In this mode the user does it, and needs no question about it.
        if (mode == Mode.SHOW && isTouch(line.step)) return show(task, line, words, before)
        become(Phase.ASKING, verdict.question.about)
        val isYes = overlay.ask(verdict.question.about, Gate.ANSWER_WINDOW)
        val permit = if (isYes) verdict.question.approve(now()) else null
        become(Phase.WORKING, words)
        if (permit == null) return failed(line, words, "the user did not allow it")
        // The yes was for what was there when we asked.
        if (!isSame(before, eyes.look(), permit)) return failed(line, words, "the screen changed while the user decided")
        permit
      }
      is Verdict.Refused -> {
        if (verdict.isYourTurn) overlay.tell(text(R.string.agent_your_turn))
        return failed(line, words, verdict.why)
      }
    }
    if (mode == Mode.SHOW && isTouch(line.step)) return show(task, line, words, before, permit)
    try {
      hands.perform(permit, before)
    } catch (problem: CannotDo) {
      return failed(line, words, problem.message.orEmpty())
    } catch (problem: RuntimeException) {
      // Such as an app that does not let itself be opened.
      return failed(line, words, "Android refused it (${problem.javaClass.simpleName})")
    }
    val note = checked(task, line, words, before)
    if (task.isLive && note?.startsWith(FAILED) != true) record += Again.text(line, permit.item, before)
    return note
  }

  /** A thing with another name gets another number. A place has no number, so there nothing may have changed. */
  private fun isSame(before: ScreenView, now: ScreenView, permit: Permit): Boolean {
    val item = permit.item ?: return now.app == before.app && now.items == before.items
    return now.app == before.app && now.item(item.number)?.box == item.box
  }

  private suspend fun checked(task: Run, line: Line, words: String, before: ScreenView): String? {
    // An app or a page may need a moment. What is expected can come later than the first change.
    val end = now() + if (line.expect != null) EXPECT_LIMIT else 0
    while (true) {
      service.waitUntilQuiet()
      if (!task.isLive) return null
      val outcome = Check.outcome(line, before, eyes.look())
      if (outcome == Outcome.FAILED && now() < end) {
        delay(200)
        continue
      }
      return when (outcome) {
        Outcome.CONFIRMED -> null.also { mark(words, Mark.DONE) }
        Outcome.UNSURE -> "Done, not proven: ${line.text}".also { mark(words, Mark.UNSURE) }
        Outcome.FAILED -> failed(line, words, "it was done, but what you expected is not there")
      }
    }
  }

  private fun isTouch(step: Step) = step is Step.Tap || step is Step.Write || step is Step.Type || step is Step.Swipe

  /** Points at the place and waits until the user has done it. */
  private suspend fun show(task: Run, line: Line, label: String, before: ScreenView, permit: Permit? = null): String? {
    val item = permit?.item ?: before.focused.takeIf { line.step is Step.Type }
    val typed = (line.step as? Step.Write)?.text ?: (line.step as? Step.Type)?.text
    val words = if (typed != null) text(R.string.agent_type_here) + typed else text(R.string.agent_tap_here)
    become(Phase.YOUR_TURN, words)
    if (item != null) overlay.point(item.box, words) else overlay.tell("$words ${line.text}")
    val end = now() + SHOW_LIMIT
    try {
      while (now() < end) {
        delay(300)
        if (!task.isLive) return null
        val after = eyes.look()
        val isDone = if (typed != null) {
          Check.outcome(line, before, after) == Outcome.CONFIRMED
        } else {
          after.app != before.app || after.items.map { it.looks } != before.items.map { it.looks }
        }
        if (!isDone) continue
        mark(label, Mark.DONE)
        return "The user did it: ${line.text}"
      }
    } finally {
      overlay.clear()
    }
    return failed(line, label, "the user did not do it in ${SHOW_LIMIT / 1000} seconds")
  }

  private fun failed(line: Line, words: String, why: String): String {
    mark(words, Mark.FAILED)
    return "$FAILED ${line.text}: $why. The steps after it were not done."
  }

  // ---- Once more, without the AI

  private suspend fun repeat(kept: Kept) {
    val task = run ?: return
    val gate = Gate(task)
    for ((i, written) in kept.steps.withIndex()) {
      val line = runCatching { Reader.read(written) }.getOrNull() ?: return
      waitForTarget(task, line.step)
      val note = doStep(task, gate, line)
      if (!task.isLive) return
      if (note?.startsWith(FAILED) == true) return askInstead(kept, i, note)
    }
    Hub.change { it.copy(said = text(R.string.agent_again_done)) }
    // It is kept already.
    record.clear()
    isAnswered = true
    become(Phase.THINKING)
  }

  /** There was a round to the AI between the steps the first time, so now we wait for the app instead. */
  private suspend fun waitForTarget(task: Run, step: Step) {
    val target = when (step) {
      is Step.Tap -> step.target
      is Step.Write -> step.target
      is Step.Swipe -> step.on
      else -> null
    } as? Target.Name ?: return
    val end = now() + TARGET_LIMIT
    while (task.isLive && now() < end && Find.one(target, eyes.look()) !is Find.Found.One) delay(150)
  }

  /** The app looks different today. The AI goes on from where it got stuck. */
  private fun askInstead(kept: Kept, done: Int, note: String) {
    if (!reach()) return
    val steps = kept.steps.take(done).joinToString("\n").ifEmpty { "(nothing)" }
    record.clear()
    become(Phase.THINKING)
    live?.say(
      "${screenNow()}\n\nThe user wants: ${kept.name}\nThese steps are done already:\n$steps\nThen this happened: $note\n" +
        "Go on from here, and repeat nothing that is done."
    )
  }

  // ---- What the user sees

  private fun mark(words: String, mark: Mark) = Hub.change { state ->
    val steps = if (state.steps.lastOrNull()?.second == Mark.RUNNING) state.steps.dropLast(1) else state.steps
    state.copy(steps = steps + (words to mark))
  }

  private fun become(phase: Phase, line: String = "") {
    if (Hub.state.phase != phase) {
      phaseSince = now()
      Hub.level = 0f
    }
    Hub.change { it.copy(phase = phase, line = line, isHeld = it.isHeld && phase == Phase.LISTENING) }
  }

  private fun problem(words: String) {
    run?.end()
    closeTalk()
    become(Phase.PROBLEM, words)
  }

  private fun text(id: Int) = service.getString(id)

  private fun now() = SystemClock.uptimeMillis()

  private companion object {
    const val FAILED = "FAILED"
    const val MOST_STEPS = 20
    const val LONGEST_NAME = 80

    const val TICK = 120L
    const val ANSWER_LIMIT = 25_000L
    const val LOST = 6_000L
    const val DEAF_LIMIT = 4_000L
    const val WORDS_LIMIT = 2_000L
    const val OWN_INTERRUPTION = 2_000L
    const val EXPECT_LIMIT = 4_000L
    const val TARGET_LIMIT = 6_000L
    const val SHOW_LIMIT = 60_000L
  }
}
