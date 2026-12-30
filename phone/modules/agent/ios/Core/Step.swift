import Foundation

enum Way: String { case up, down, left, right }

enum Button: String { case back, home, recents, notifications, enter }

/// How the AI names a thing.
enum Target: Equatable {
  case number(Int)
  case name(String)
  /// A place in the last picture, from 0 to 1000 on both sides, and what the AI sees there.
  case place(x: Int, y: Int, label: String)
}

enum Step: Equatable {
  case open(String)
  case go(URL)
  case tap(Target, isLong: Bool)
  /// Replaces the text of a field.
  case write(Target, String)
  /// Types at the cursor.
  case type(String)
  case press(Button)
  case scroll(Way, times: Int, inside: Target?)
  case scrollTo(String)
  case swipe(Way, on: Target)
  case wait(Double)
  case waitFor(String)
}

/// What the AI expects afterwards.
enum Expect: Equatable {
  case see(String)
  case gone(String)
}

struct Line: Equatable {
  var step: Step
  var expect: Expect?
  var text: String
}

struct BadStep: Error, Equatable {
  let message: String
}

/// Reads the lines of the AI, one step each. The same words as on Android.
enum Reader {
  private static let help = "use open, go, tap, long-press, write, type, press, scroll, swipe or wait"
  private static let mostWait = 10.0

  static func read(_ line: String) throws -> Line {
    let text = trim(line)
    if let arrow = text.range(of: " -> ", options: .backwards),
      let expect = expect(trim(String(text[arrow.upperBound...])))
    {
      return Line(step: try step(trim(String(text[..<arrow.lowerBound]))), expect: expect, text: text)
    }
    return Line(step: try step(text), expect: nil, text: text)
  }

  /// Text that is typed may contain an arrow too.
  private static func expect(_ text: String) -> Expect? {
    let (word, rest) = split(text)
    guard !rest.isEmpty else { return nil }
    switch word {
    case "see": return .see(unquote(rest))
    case "gone": return .gone(unquote(rest))
    default: return nil
    }
  }

  private static func step(_ text: String) throws -> Step {
    let (word, rest) = split(text)
    if rest.isEmpty && word != "wait" { throw BadStep(message: "“\(text)”: \(help)") }
    switch word {
    case "open": return .open(unquote(rest))
    case "go": return .go(try address(unquote(rest)))
    case "tap": return .tap(try target(rest), isLong: false)
    case "long-press": return .tap(try target(rest), isLong: true)
    case "write":
      guard let at = rest.range(of: " = ") else { throw BadStep(message: "“\(text)”: use write Field = text") }
      return .write(try target(String(rest[..<at.lowerBound])), String(rest[at.upperBound...]))
    case "type": return .type(rest)
    case "press":
      guard let button = Button(rawValue: rest.lowercased()) else {
        throw BadStep(message: "“\(text)”: press knows back, home, recents, notifications and enter")
      }
      return .press(button)
    case "scroll": return try scroll(rest)
    case "swipe":
      let (first, on) = split(rest)
      guard on.hasPrefix("on ") else { throw BadStep(message: "“\(text)”: use swipe left on Name") }
      return .swipe(try way(first), on: try target(String(on.dropFirst(3))))
    case "wait":
      if rest.hasPrefix("for ") { return .waitFor(unquote(String(rest.dropFirst(4)))) }
      return .wait(min(max(Double(rest) ?? 1, 0.1), mostWait))
    default: throw BadStep(message: "“\(text)”: \(help)")
    }
  }

  private static func scroll(_ rest: String) throws -> Step {
    let (first, more) = split(rest)
    if first == "to" { return .scrollTo(unquote(more)) }
    let parts = more.range(of: "in ")
    let inside = try parts.map { try target(String(more[$0.upperBound...])) }
    let times = Int(trim(String(more[..<(parts?.lowerBound ?? more.endIndex)]))) ?? 1
    return .scroll(try way(first), times: min(max(times, 1), 10), inside: inside)
  }

  private static func way(_ word: String) throws -> Way {
    guard let way = Way(rawValue: word) else { throw BadStep(message: "“\(word)”: use up, down, left or right") }
    return way
  }

  private static func target(_ text: String) throws -> Target {
    let name = trim(text)
    if name.hasPrefix("at ") {
      let halves = name.dropFirst(3).components(separatedBy: " = ")
      let place = halves[0].split(separator: ",").compactMap { Int(trim(String($0))) }
      let label = trim(halves.dropFirst().joined(separator: " = "))
      guard place.count == 2, !label.isEmpty else {
        throw BadStep(message: "“\(name)”: say what is there: tap at 500,300 = Play")
      }
      guard place.allSatisfy((0...1000).contains) else { throw BadStep(message: "“\(name)”: places go from 0 to 1000") }
      return .place(x: place[0], y: place[1], label: unquote(label))
    }
    if name.hasPrefix("#"), let number = Int(name.dropFirst()) { return .number(number) }
    let plain = unquote(name)
    guard !plain.isEmpty else { throw BadStep(message: "a name is missing") }
    return .name(plain)
  }

  /// Only web pages. Another kind of link could start something in any app.
  private static func address(_ text: String) throws -> URL {
    let address = text.contains("://") ? text : "https://" + text
    guard !address.contains(where: \.isWhitespace), let parts = URLComponents(string: address), let url = parts.url,
      ["http", "https"].contains(parts.scheme?.lowercased()), parts.user == nil, parts.host?.contains(".") == true
    else { throw BadStep(message: "“\(text)”: go opens only web pages, such as example.org") }
    return url
  }

  private static func split(_ text: String) -> (String, String) {
    let word = text.prefix { !$0.isWhitespace }
    return (word.lowercased(), trim(String(text.dropFirst(word.count))))
  }

  private static func trim(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

  private static func unquote(_ text: String) -> String {
    let inner = trim(text)
    guard inner.count >= 2, let first = inner.first, let last = inner.last,
      ["\"\"", "“”", "«»"].contains("\(first)\(last)")
    else { return inner }
    return trim(String(inner.dropFirst().dropLast()))
  }
}
