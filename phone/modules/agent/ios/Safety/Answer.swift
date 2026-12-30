/// What the user said after "Are you sure?". Unclear approves nothing.
enum Answer { case yes, no, unclear }

enum Spoken {
  /// Yes only for a short fixed phrase with nothing around it. A bare "yes" is
  /// left out on purpose: it is the word most often heard from a video or
  /// another person. Any "no" wins.
  static func answer(_ heard: String) -> Answer {
    let plain = Letters.simple(heard)
    if plain.split(separator: " ").contains(where: { Lists.all.no.contains(String($0)) }) { return .no }
    return Lists.all.yes.contains(plain) ? .yes : .unclear
  }

  /// Only a plain "stop". "Stop the music" is an order.
  static func isStop(_ heard: String) -> Bool { Lists.all.stop.contains(Letters.simple(heard)) }

  /// Such as "goodbye", with nothing around it. The conversation is over.
  static func isEnd(_ heard: String) -> Bool { Lists.all.end.contains(Letters.simple(heard)) }
}
