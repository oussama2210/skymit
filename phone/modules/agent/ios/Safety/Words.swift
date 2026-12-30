import Foundation

/// The word lists that Android and iPhone share, from `phone/shared/words.json`.
/// They are written in small letters, without accents and punctuation.
struct Lists: Decodable {
  let delete: [String]
  let secretField: [String]
  let beforeSecret: [String]
  let yes: [String]
  let no: [String]
  let stop: [String]
  let end: [String]

  /// Without its rules the app must not work, so a missing file ends it at once.
  static let all: Lists = {
    guard let file = SharedFiles.url("words"), let data = try? Data(contentsOf: file),
      let lists = try? JSONDecoder().decode(Lists.self, from: data)
    else { fatalError("words.json is missing or broken") }
    return lists
  }()
}

/// Finds words in names that an app, a web page or an email chose.
enum Words {
  /// Whether something with this name deletes.
  static func deletes(_ name: String) -> Bool { containsAny(name, Lists.all.delete) }

  /// Whether a field with this name must never be typed into.
  static func isSecretField(_ name: String) -> Bool { containsAny(name, Lists.all.secretField) }

  private static func containsAny(_ name: String, _ phrases: [String]) -> Bool {
    let readings = readings(name)
    return phrases.contains { phrase in
      let wanted = phrase.split(separator: " ").map(String.init)
      return readings.contains { words in
        words.count >= wanted.count
          && (0...(words.count - wanted.count)).contains { Array(words[$0..<($0 + wanted.count)]) == wanted }
      }
    }
  }

  /// A name can be written to avoid a word list. So there are three readings:
  /// plain, split at capitals ("sendMessage"), and joined ("S E N D").
  private static func readings(_ name: String) -> [[String]] {
    var plain = [""]
    var split = [""]
    var afterSmallLetter = false
    for c in Letters.visible(name) {
      guard c.isLetter else {
        plain.append("")
        split.append("")
        afterSmallLetter = false
        continue
      }
      if c.isUppercase && afterSmallLetter { split.append("") }
      afterSmallLetter = c.isLowercase
      let letter = c.lowercased().map(Letters.plain).joined()
      plain[plain.count - 1] += letter
      split[split.count - 1] += letter
    }
    plain.removeAll(where: \.isEmpty)
    split.removeAll(where: \.isEmpty)
    var readings = [plain]
    if split != plain { readings.append(split) }
    if plain.count > 1 && plain.allSatisfy({ $0.count == 1 }) { readings.append([plain.joined()]) }
    return readings
  }
}

enum Letters {
  /// Small letters, no accents or punctuation, one space between words.
  static func simple(_ text: String) -> String {
    visible(text).lowercased()
      .map { $0.isLetter || $0.isNumber ? plain($0) : " " }
      .joined()
      .split(separator: " ")
      .joined(separator: " ")
  }

  /// Without characters that nobody can see but that would split a word. Accents
  /// that are stored apart become one with their letter.
  static func visible(_ text: String) -> String {
    let kept = text.unicodeScalars.filter { scalar in
      switch scalar.value {
      case 0xAD, 0x34F, 0x61C, 0x180E, 0xFEFF, 0x200B...0x200F, 0x202A...0x202E, 0x2060...0x206F,
        0x300...0x36F, 0xFE00...0xFE0F:
        return false
      default:
        return true
      }
    }
    return String(String.UnicodeScalarView(kept)).precomposedStringWithCanonicalMapping
  }

  private static let same: [Character: String] = {
    let groups = [
      "a": "àáâãäåаα", "b": "вβ", "c": "çс", "d": "ԁ", "e": "èéêëеε", "h": "нη", "i": "ìíîïıіι", "j": "ј",
      "k": "кκ", "l": "ӏ", "m": "мμ", "n": "ñ", "o": "òóôõöоο", "p": "рρ", "s": "ѕ", "t": "тτ", "u": "ùúûü",
      "v": "ν", "x": "хχ", "y": "ýÿуυ", "oe": "œ", "ae": "æ",
    ]
    var same = [Character: String]()
    for (letter, others) in groups { for other in others { same[other] = letter } }
    for (wide, letter) in zip("ａｂｃｄｅｆｇｈｉｊｋｌｍｎｏｐｑｒｓｔｕｖｗｘｙｚ", "abcdefghijklmnopqrstuvwxyz") {
      same[wide] = String(letter)
    }
    return same
  }()

  /// The plain letter for one with an accent, or for one from another alphabet that looks the same.
  static func plain(_ c: Character) -> String { same[c] ?? String(c) }
}
