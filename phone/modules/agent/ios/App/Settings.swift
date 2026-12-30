import Foundation
import Security

/// What the user has chosen. The Gemini key is in the Keychain, only on this phone.
enum Settings {
  private static let store = UserDefaults.standard

  static var mode: String {
    get { store.string(forKey: "agent.mode") == "show" ? "show" : "do" }
    set { store.set(newValue, forKey: "agent.mode") }
  }

  /// It asks back, tells what it does, and listens for an answer.
  static var talks: Bool {
    get { store.object(forKey: "agent.talks") as? Bool ?? true }
    set { store.set(newValue, forKey: "agent.talks") }
  }

  private static let place: [CFString: Any] = [
    kSecClass: kSecClassGenericPassword, kSecAttrService: "dev.skymitt.phone", kSecAttrAccount: "gemini",
  ]

  static var hasKey: Bool { key != nil }

  static var key: String? {
    var result: CFTypeRef?
    let query = place.merging([kSecReturnData: true, kSecMatchLimit: kSecMatchLimitOne]) { $1 }
    guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess, let data = result as? Data else { return nil }
    return String(data: data, encoding: .utf8)
  }

  static func saveKey(_ key: String) {
    deleteKey()
    let item = place.merging([
      kSecValueData: Data(key.utf8), kSecAttrAccessible: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
    ]) { $1 }
    SecItemAdd(item as CFDictionary, nil)
  }

  static func deleteKey() { SecItemDelete(place as CFDictionary) }
}
