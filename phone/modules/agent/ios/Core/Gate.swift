import Foundation

/// Stops a task from any thread, at once. The number is odd while a task runs and
/// even while nothing does. Every permission carries the number of its task, so
/// nothing that was allowed before a stop can still happen after it.
final class StopSwitch: @unchecked Sendable {
  private let lock = NSLock()
  private var epoch = 0

  var isWorking: Bool { lock.withLock { epoch % 2 == 1 } }

  /// Begins a task and ends the one before.
  func begin() -> Run {
    lock.withLock {
      epoch += epoch % 2 == 0 ? 1 : 2
      return Run(stopSwitch: self, number: epoch)
    }
  }

  /// True if a task was running.
  @discardableResult
  func stop() -> Bool {
    lock.withLock {
      guard epoch % 2 == 1 else { return false }
      epoch += 1
      return true
    }
  }

  fileprivate func isLive(_ number: Int) -> Bool { lock.withLock { epoch == number } }

  fileprivate func end(_ number: Int) { lock.withLock { if epoch == number { epoch += 1 } } }
}

/// One task, from the wish of the user until it ends.
struct Run: Sendable {
  fileprivate let stopSwitch: StopSwitch
  fileprivate let number: Int

  var isLive: Bool { stopSwitch.isLive(number) }

  /// Does nothing if it was stopped already or a newer task runs.
  func end() { stopSwitch.end(number) }
}

/// The permission for one step. Only the gate makes one, and it works once, for a
/// short time, and only until the user stops the task.
final class Permit {
  /// The thing that the gate has judged. Compare it with the screen right before acting.
  let item: Item?
  private let run: Run
  private let step: Step
  private let startBefore: TimeInterval
  private var isUsed = false

  fileprivate init(run: Run, step: Step, item: Item?, startBefore: TimeInterval) {
    self.run = run
    self.step = step
    self.item = item
    self.startBefore = startBefore
  }

  /// Ask this before every single touch.
  var isLive: Bool { run.isLive }

  /// Gives the step once. Nil if the task was stopped, or the permission is used or too old.
  func use(now: TimeInterval) -> Step? {
    guard !isUsed, run.isLive, now <= startBefore else { return nil }
    isUsed = true
    return step
  }

  fileprivate func later(_ startBefore: TimeInterval) -> Permit {
    Permit(run: run, step: step, item: item, startBefore: startBefore)
  }
}

/// Waits for the answer of the user.
final class Question {
  /// What would be deleted, for the screen. Never read aloud.
  let about: String
  private let permit: Permit
  private let answerBefore: TimeInterval
  private var isAnswered = false

  fileprivate init(permit: Permit, about: String, answerBefore: TimeInterval) {
    self.permit = permit
    self.about = about
    self.answerBefore = answerBefore
  }

  /// Call it only for a real answer: a tap on "Yes", or the spoken phrase.
  func approve(now: TimeInterval) -> Permit? {
    guard !isAnswered, permit.isLive, now <= answerBefore else { return nil }
    isAnswered = true
    return permit.later(now + Gate.startWindow)
  }
}

enum Verdict {
  case allowed(Permit)
  case ask(Question)
  /// With `isYourTurn`, the user does it alone, such as typing a password.
  case refused(String, isYourTurn: Bool)
}

/// The only place that decides if a step may happen. One gate serves one task. Times are in seconds.
struct Gate {
  /// No answer in this time means no.
  static let answerWindow: TimeInterval = 30
  /// A permission that waits longer than this is worth nothing.
  static let startWindow: TimeInterval = 5

  let run: Run

  func review(_ step: Step, _ screen: ScreenView, now: TimeInterval) -> Verdict {
    guard run.isLive else { return .refused("the task was stopped", isYourTurn: false) }
    if screen.isSystemQuestion && isTouch(step) {
      return .refused("iOS asks the user something here. Only the user answers that", isYourTurn: true)
    }

    let target = target(step)
    var item: Item?
    var label: String?
    if case .place(let x, let y, let said)? = target {
      item = screen.at(x * screen.width / 1000, y * screen.height / 1000)
      label = said
    } else if let target {
      switch Find.one(target, screen) {
      case .one(let found): item = found
      case .problem(let why): return .refused(why, isYourTurn: false)
      }
    } else if types(step) || step == .press(.enter) {
      item = screen.focused
    }
    if let item, !item.isEnabled { return .refused("#\(item.number) cannot be used right now", isYourTurn: false) }

    if types(step), let item, item.isPassword || (item.role == .field && Words.isSecretField(item.name)) {
      return .refused("this field is for a password or a bank card. The user types that alone", isYourTurn: true)
    }

    let permit = Permit(run: run, step: step, item: item, startBefore: now + Self.startWindow)
    var names = [item?.name, label].compactMap { $0 }
    if case .open(let app) = step { names.append(app) }
    // What the AI says about a place can only add a question.
    if canDelete(step), item?.role != .field, let doomed = names.first(where: Words.deletes) {
      return .ask(Question(permit: permit, about: doomed, answerBefore: now + Self.answerWindow))
    }
    return .allowed(permit)
  }

  /// Opening something else or going back is the way out.
  private func isTouch(_ step: Step) -> Bool {
    switch step {
    case .open, .press, .wait, .waitFor: return false
    case .go, .tap, .write, .type, .scroll, .scrollTo, .swipe: return true
    }
  }

  private func types(_ step: Step) -> Bool {
    switch step {
    case .write, .type: return true
    default: return false
    }
  }

  private func canDelete(_ step: Step) -> Bool {
    switch step {
    case .tap, .swipe, .open: return true
    default: return false
    }
  }

  private func target(_ step: Step) -> Target? {
    switch step {
    case .tap(let target, _), .write(let target, _), .swipe(_, let target): return target
    case .scroll(_, _, let inside): return inside
    case .open, .go, .type, .press, .scrollTo, .wait, .waitFor: return nil
    }
  }
}
