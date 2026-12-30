import Foundation

/// A place on the screen, in points.
struct Box: Equatable {
  var left: Int, top: Int, right: Int, bottom: Int

  var centerX: Int { (left + right) / 2 }
  var centerY: Int { (top + bottom) / 2 }
  var area: Int { (right - left) * (bottom - top) }

  func contains(_ x: Int, _ y: Int) -> Bool { x >= left && x < right && y >= top && y < bottom }
}

enum Role: String { case button, field, `switch`, list, image, text, item }

/// One thing on the screen. Its number stays the same as long as the thing is there.
struct Item: Equatable {
  var number: Int
  var role: Role
  /// Never the content of a password field.
  var name: String
  var value = ""
  var box: Box
  var isPassword = false
  var isEnabled = true
  var isFocused = false
  var isChecked: Bool?
  var canTap = false
  var canScroll = false
}

/// What was on the screen at one moment.
struct ScreenView: Equatable {
  /// The bundle id, such as `com.apple.Preferences`.
  var app: String
  var appName: String
  var title: String
  var width: Int
  var height: Int
  var items: [Item]
  /// iOS asks for a permission or a password.
  var isSystemQuestion = false

  func item(_ number: Int) -> Item? { items.first { $0.number == number } }

  /// The smallest thing at this place.
  func at(_ x: Int, _ y: Int) -> Item? {
    items.filter { $0.box.contains(x, y) }.min { $0.box.area < $1.box.area }
  }

  var focused: Item? { items.first { $0.isFocused && $0.role == .field } }
}

/// Finds the one thing that the AI means, or says why that is not possible.
enum Find {
  enum Found: Equatable {
    case one(Item)
    case problem(String)
  }

  static func one(_ target: Target, _ screen: ScreenView) -> Found {
    switch target {
    case .number(let number):
      return screen.item(number).map(Found.one) ?? .problem("#\(number) is not on the screen any more")
    case .name(let name): return byName(name, screen)
    case .place: return .problem("a place has no number")
    }
  }

  static func shows(_ text: String, _ screen: ScreenView) -> Bool {
    let wanted = Letters.simple(text)
    guard !wanted.isEmpty else { return false }
    return Letters.simple(screen.title).contains(wanted)
      || screen.items.contains { Letters.simple($0.name).contains(wanted) || Letters.simple($0.value).contains(wanted) }
  }

  private static func byName(_ name: String, _ screen: ScreenView) -> Found {
    func simple(_ text: String) -> String {
      let plain = Letters.simple(text)
      return plain.isEmpty ? text.trimmingCharacters(in: .whitespaces) : plain
    }
    let wanted = simple(name)
    var found = screen.items.filter { simple($0.name) == wanted }
    if found.isEmpty { found = screen.items.filter { " \(simple($0.name)) ".contains(" \(wanted) ") } }
    // A text and the button around it often have the same name.
    let tappable = found.filter { $0.canTap && $0.isEnabled }
    let best = tappable.isEmpty ? found : tappable
    switch best.count {
    case 0: return .problem("there is no “\(name)” on the screen")
    case 1: return .one(best[0])
    default:
      let names = best.prefix(6).map { "#\($0.number) \($0.role.rawValue)" }.joined(separator: ", ")
      return .problem("there are \(best.count) things named “\(name)”: \(names)")
    }
  }
}
