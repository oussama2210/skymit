import Foundation

/// Finds secrets that an app shows as ordinary text, so that neither the list of
/// the screen nor a picture gives them to the AI. The same rules as on Android
/// and in `crates/safety/src/secrets.rs`.
enum Secrets {
  static let hidden = "•••"

  static func shows(_ text: String) -> Bool { hasNumber(text) || hasPassword(text) }

  static func hide(_ text: String) -> String { shows(text) ? hidden : text }

  private static func hasNumber(_ text: String) -> Bool {
    func isPlain(_ c: Character) -> Bool { c.isASCII && (c.isLetter || c.isNumber) }
    let pieces = text.split { !(isPlain($0) || " -\u{a0}\u{202f}".contains($0)) }
    return pieces.contains { piece in
      let words = piece.split { !isPlain($0) }
      return words.indices.contains { start in
        var number = ""
        return words[start...].contains { word in
          number += word
          return isCard(number) || isAccount(number)
        }
      }
    }
  }

  /// The check that all bank cards use (Luhn).
  private static func isCard(_ number: String) -> Bool {
    let digits = number.compactMap(\.wholeNumberValue)
    guard (13...19).contains(number.count), digits.count == number.count, digits[0] != 0 else { return false }
    let sum = digits.reversed().enumerated().reduce(0) { sum, next in
      let digit = next.element * (next.offset % 2 == 1 ? 2 : 1)
      return sum + digit / 10 + digit % 10
    }
    return sum % 10 == 0
  }

  /// The check of an international bank account number (IBAN).
  private static func isAccount(_ number: String) -> Bool {
    let c = Array(number)
    guard (15...34).contains(c.count), c[0].isUppercase, c[1].isUppercase, c[2].isNumber, c[3].isNumber
    else { return false }
    let rest = (c[4...] + c[..<4]).reduce(0) { rest, c in
      let value = c.hexOrLetterValue
      return (rest * (value < 10 ? 10 : 100) + value) % 97
    }
    return rest == 1
  }

  /// Such as "Password: hunter2" or "Your verification code is 493 021".
  private static func hasPassword(_ text: String) -> Bool {
    let plain = String(
      text.lowercased().map { c -> Character in
        switch c {
        case "é", "è", "ê": return "e"
        case "\u{a0}", "\u{202f}": return " "
        default: return c
        }
      })
    return Lists.all.beforeSecret.contains { word in
      var from = plain.startIndex
      while let at = plain.range(of: word, range: from..<plain.endIndex) {
        let isWhole = at.lowerBound == plain.startIndex || !isLetterOrNumber(plain[plain.index(before: at.lowerBound)])
        if isWhole && follows(trimStart(plain[at.upperBound...])) { return true }
        from = plain.index(after: at.lowerBound)
      }
      return false
    }
  }

  private static func follows(_ after: Substring) -> Bool {
    let verb = ["is", "est"].first { after.hasPrefix($0) }
    let marked = trimStart(after.dropFirst(verb?.count ?? 0))
    if marked.hasPrefix(":") || marked.hasPrefix("=") {
      // "Password: required" is a hint, not a password.
      let value = firstWord(marked.dropFirst())
      return value.count >= 3 && value.contains { !$0.isLetter }
    }
    guard let verb, after.hasPrefix(verb + " ") else { return false }
    let value = firstWord(marked)
    return value.count >= 3 && value.contains(where: \.isNumber)
  }

  private static func isLetterOrNumber(_ c: Character) -> Bool { c.isLetter || c.isNumber }
  private static func trimStart(_ text: Substring) -> Substring { text.drop(while: \.isWhitespace) }
  private static func firstWord(_ text: Substring) -> Substring { trimStart(text).prefix { !$0.isWhitespace } }
}

extension Character {
  /// 0 to 9 for digits, 10 to 35 for the letters A to Z.
  fileprivate var hexOrLetterValue: Int {
    if let digit = wholeNumberValue { return digit }
    guard let ascii = uppercased().first?.asciiValue, (65...90).contains(ascii) else { return 0 }
    return Int(ascii) - 55
  }
}
