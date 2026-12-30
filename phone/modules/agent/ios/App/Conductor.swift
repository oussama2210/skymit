import Foundation
import UIKit

/// What the screens show. It never has the key in it.
struct AgentState: Equatable {
  var phase = "off"
  var line = ""
  var heard = ""
  var said = ""
  var steps: [[String: String]] = []
  /// A conversation is open. It goes on until the user ends it.
  var isTalk = false

  var forScreens: [String: Any] {
    [
      "phase": phase, "line": line, "heard": heard, "said": said, "steps": steps, "isTalk": isTalk,
      "isHeld": false, "canKeep": false,
    ]
  }
}

/// Voice in, steps out, as on Android. **iPhone control is not built yet:** iOS
/// gives apps no way to touch other apps, so for now it talks and opens web pages.
@MainActor
final class Conductor {
  static let shared = Conductor()

  var onState: ((AgentState) -> Void)?
  private(set) var state = AgentState() {
    didSet { if state != oldValue { onState?(state) } }
  }

  private let stopSwitch = StopSwitch()
  private var run: Run?
  private var live: Live?
  private var talks = true
  /// The microphone is on for the user, until the conversation or the one wish is over.
  private var isHearing = false
  /// The last answer stays on the screen until something new comes.
  private var isNextTurn = false
  /// The AI has said everything about this wish.
  private var isAnswered = false
  /// The user has said goodbye.
  private var isLast = false
  /// What the user is saying right now, and when the last word came.
  private var (sentence, lastWord) = ("", Date.distantPast)
  /// The last sign of life, and the times when the connection broke.
  private var (lastSign, drops) = (Date(), [Date]())
  /// Words that come right after a stop belong to what was stopped.
  private var stoppedAt = Date.distantPast
  /// What was said last, for the next connection.
  private var memory: [String] = []
  private var watching: Task<Void, Never>?
  private lazy var sound: Sound = Sound { [weak self] piece in
    // It must not hear itself.
    guard let self, !self.sound.isSpeaking else { return }
    self.live?.hear(piece)
  }

  func begin() -> Bool {
    guard (try? sound.begin()) != nil else { return false }
    state = AgentState(phase: "ready")
    return true
  }

  func end() {
    endTalk()
    watching?.cancel()
    live?.close()
    live = nil
    memory = []
    sound.end()
    state = AgentState()
  }

  /// Ends the task at once. An open conversation goes on, and waits for the next wish.
  func stop() {
    let wasWorking = stopSwitch.stop()
    sound.stopVoice()
    (sentence, isAnswered, isNextTurn, stoppedAt) = ("", false, true, Date())
    guard state.phase != "off" else { return }
    guard state.isTalk else { return endTalk() }
    // This also ends what it is just about to say.
    if wasWorking { live?.say("The user stopped you. Do nothing, and wait for the next wish.", isOver: false) }
    (state.phase, state.line, state.heard) = ("listening", "", "")
    lastSign = Date()
  }

  /// Ends the task and the conversation, and closes the microphone.
  func endTalk(_ why: String = "") {
    stopSwitch.stop()
    sound.stopVoice()
    closeMicrophone()
    if state.phase != "off" { (state.phase, state.line) = ("ready", why) }
  }

  private func closeMicrophone() {
    if isHearing { live?.endOfSound() }
    (isHearing, isLast, sentence) = (false, false, "")
    state.isTalk = false
    sound.close()
  }

  /// Opens a conversation. It goes on until the user ends it.
  func listen() {
    guard newWish() else { return }
    guard sound.open() else { return problem("The microphone is not free or not allowed.", "Le micro est occupé ou n’est pas autorisé.") }
    (isHearing, state.isTalk, state.phase, lastSign) = (true, Settings.talks, "listening", Date())
    watch()
  }

  func ask(_ wish: String) {
    guard newWish() else { return }
    (state.heard, state.phase, lastSign) = (wish, "thinking", Date())
    live?.say("The user writes: \(wish)")
    watch()
  }

  private func newWish() -> Bool {
    guard state.phase != "off" else { return false }
    sound.stopVoice()
    (isNextTurn, isAnswered, isLast, sentence) = (false, false, false, "")
    run = stopSwitch.begin()
    state = AgentState(phase: "connecting", isTalk: state.isTalk)
    if let live, !live.isGone, !live.isWorn, talks == Settings.talks { return true }
    return connect()
  }

  private func connect() -> Bool {
    live?.close()
    guard let key = Settings.key else {
      problem("Your Gemini key is missing. Add it in the app.", "Il manque ta clé Gemini. Ajoute-la dans l’application.")
      return false
    }
    talks = Settings.talks
    live = Live(key: key, instructions: Self.instructions(talks: talks)) { [weak self] from, event in
      guard let self, from === self.live else { return }
      self.note(event)
    }
    // For the user it is still the same conversation.
    if !memory.isEmpty { live?.say("This is what was said a moment ago:\n\(memory.joined(separator: "\n"))", isOver: false) }
    return true
  }

  /// Runs as long as something goes on. All times and limits are here.
  private func watch() {
    watching?.cancel()
    watching = Task {
      while !Task.isCancelled, !["off", "ready", "problem"].contains(state.phase) {
        try? await Task.sleep(for: .milliseconds(120))
        if !Task.isCancelled { lookAfter() }
      }
    }
  }

  private func lookAfter() {
    // The system can take the microphone away, such as for another app.
    if isHearing && !sound.isOpen { _ = sound.open() }
    let quiet = Date().timeIntervalSince(lastSign)
    switch state.phase {
    case "listening":
      if !sentence.isEmpty && Date().timeIntervalSince(lastWord) > Self.pause {
        if endsHere() { return }
        (sentence, state.phase, lastSign) = ("", "thinking", Date())
      } else if quiet > (state.isTalk ? 300 : 15) {
        endTalk(state.isTalk ? Self.words("It was quiet for 5 minutes, so I closed the microphone.", "Rien pendant 5 minutes, alors j’ai fermé le micro.") : "")
      }
    case "connecting", "thinking", "speaking":
      if sound.isSpeaking {
        lastSign = Date()
        return
      }
      if isAnswered || quiet > (state.phase == "speaking" ? 6 : 25) { nextTurn() }
    default: break
    }
  }

  /// The answer is complete. A conversation goes on, and everything else rests.
  private func nextTurn() {
    if !state.heard.isEmpty || !state.said.isEmpty {
      memory = (memory + ["User: \(state.heard.prefix(400))\nYou: \(state.said.prefix(400))"]).suffix(8)
    }
    isAnswered = false
    guard state.isTalk, !isLast else { return endTalk() }
    // Permissions of the last wish are worth nothing for the next one.
    run = stopSwitch.begin()
    (isNextTurn, sentence, lastSign) = (true, "", Date())
    if live?.isWorn == true && !connect() { return }
    (state.phase, state.line, state.heard) = ("listening", "", "")
  }

  /// The user can end the conversation with words too. After "goodbye" it still answers.
  private func endsHere() -> Bool {
    if Spoken.isStop(sentence) {
      endTalk()
      return true
    }
    if Spoken.isEnd(sentence) { isLast = true }
    return false
  }

  /// The first sign of a new wish makes room for it.
  private func makeRoom() {
    if isNextTurn { (isNextTurn, state.said, state.steps, state.line) = (false, "", [], "") }
  }

  private func note(_ event: LiveEvent) {
    let isLive = run?.isLive == true
    switch event {
    case .ready:
      if state.phase == "connecting" { state.phase = isHearing && state.heard.isEmpty ? "listening" : "thinking" }
    case .heard(let words): heard(words)
    case .said(let words):
      guard isLive else { return }
      makeRoom()
      state.said += words
    case .voice(let piece):
      guard isLive, state.phase != "listening" || !endsHere() else { return }
      makeRoom()
      isAnswered = false
      if !state.isTalk { closeMicrophone() }
      sound.play(piece)
      (state.phase, lastSign) = ("speaking", Date())
    case .call(let call):
      makeRoom()
      isAnswered = false
      live?.answer(call, isLive ? doSteps(call) : "the user stopped the task", isQuiet: !isLive)
      if isLive { (state.phase, lastSign) = ("thinking", Date()) }
    case .cancelled: break
    case .interrupted: sound.stopVoice()
    case .turnOver:
      if isLive && state.phase != "listening" { isAnswered = state.isTalk || !state.said.isEmpty }
    case .gone(let why): gone(why)
    }
  }

  private func heard(_ words: String) {
    guard isHearing else { return }
    if Date().timeIntervalSince(lastWord) > Self.pause { sentence = "" }
    sentence += words
    (lastWord, lastSign) = (Date(), Date())
    // While it only listens, "stop" may still become "stop the music".
    if Spoken.isStop(sentence) && state.phase != "listening" { return stop() }
    if run?.isLive != true {
      guard Date().timeIntervalSince(stoppedAt) > 1.5 else { return sentence = "" }
      run = stopSwitch.begin()
    }
    makeRoom()
    state.heard += words
    if state.phase == "thinking" { state.phase = "listening" }
  }

  /// In a conversation, a broken connection is only a short pause.
  private func gone(_ why: LiveProblem) {
    let wasNeeded = run?.isLive == true || isHearing
    live = nil
    drops.removeAll { Date().timeIntervalSince($0) > 60 }
    var canRetry = false
    switch why {
    case .ended, .noConnection: canRetry = state.isTalk && drops.count < 3
    default: break
    }
    if canRetry {
      drops.append(Date())
      state.phase = "connecting"
      Task {
        try? await Task.sleep(for: .seconds(drops.count))
        guard state.isTalk, state.phase == "connecting", connect() else { return }
        if !state.heard.isEmpty { live?.say("The connection broke in the middle. The user wants: \(state.heard)") }
      }
    } else if wasNeeded {
      stopSwitch.stop()
      closeMicrophone()
      tell(why)
    }
  }

  private func doSteps(_ call: LiveCall) -> String {
    guard let run, let written = call.args["steps"] as? [String] else { return "steps is missing." }
    let nothing = ScreenView(app: "", appName: "", title: "", width: 0, height: 0, items: [])
    do {
      // All of them first, so that half a plan never runs.
      for line in try written.prefix(20).map(Reader.read) {
        guard case .allowed(let permit) = Gate(run: run).review(line.step, nothing, now: now),
          case .go(let url)? = permit.use(now: now), UIApplication.shared.applicationState == .active
        else {
          state.steps.append(["text": line.text, "mark": "failed"])
          return "FAILED \(line.text): on iPhone only go works so far, and only while the app is open."
        }
        UIApplication.shared.open(url)
        state.steps.append(["text": line.text, "mark": "unsure"])
      }
      return "Opened, not proven."
    } catch {
      return "Nothing was done. \((error as? BadStep)?.message ?? "")"
    }
  }

  private var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

  private func tell(_ why: LiveProblem) {
    switch why {
    case .noConnection: problem("Google cannot be reached. Is the internet on?", "Google est injoignable. Internet est-il activé ?")
    case .wrongKey: problem("Google did not accept the key.", "Google n’a pas accepté la clé.")
    case .noQuota: problem("This key is used up for now.", "Cette clé est épuisée pour le moment.")
    case .ended: problem("Google ended the connection. Tap to try again.", "Google a mis fin à la connexion. Appuie pour réessayer.")
    case .refused(let says): problem("Google says: \(says)", "Google dit : \(says)")
    }
  }

  private func problem(_ english: String, _ french: String) {
    run?.end()
    closeMicrophone()
    (state.phase, state.line) = ("problem", Self.words(english, french))
  }

  private static func words(_ english: String, _ french: String) -> String {
    Locale.preferredLanguages.first?.hasPrefix("fr") == true ? french : english
  }

  /// The words come in pieces. After this many seconds, a new sentence begins.
  private static let pause = 1.2

  private static func instructions(talks: Bool) -> String {
    """
    You are Skymitt, a helping hand on the user's iPhone. Speak the language of the user, mostly English or French. \
    \(talks ? "Have a warm, plain and short conversation. It stays open until the user ends it. If a wish is unclear, ask one short question." : "Say as little as possible.")
    You cannot see the screen or touch other apps on an iPhone yet. Say so honestly if the user asks for it. \
    With the tool do you can open a web page, one step in a string: go example.org
    Never say that something is done if it is not. Never ask for passwords, codes or bank cards.
    """
  }
}
