import Foundation

/// Finds the files of `phone/shared`, in the app and in the tests.
enum SharedFiles {
  private final class Here {}

  static func url(_ name: String) -> URL? {
    #if SWIFT_PACKAGE
      // From phone/modules/agent/ios/Safety to phone/shared.
      var folder = URL(fileURLWithPath: #filePath)
      for _ in 0..<5 { folder.deleteLastPathComponent() }
      return folder.appendingPathComponent("shared/\(name).json")
    #else
      let home = Bundle(for: Here.self)
      guard let box = home.url(forResource: "SkymittShared", withExtension: "bundle") else { return nil }
      return Bundle(url: box)?.url(forResource: name, withExtension: "json")
    #endif
  }
}
