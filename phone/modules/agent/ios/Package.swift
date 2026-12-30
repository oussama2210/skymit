// swift-tools-version:5.9
// Only for the tests of the rules, on a Mac: `swift test`. The app uses the podspec.
import PackageDescription

let package = Package(
  name: "SkymittRules",
  platforms: [.iOS(.v16), .macOS(.v13)],
  targets: [
    .target(name: "SkymittRules", path: ".", exclude: ["Tests", "App", "SkymittAgent.podspec"], sources: ["Core", "Safety"]),
    .testTarget(name: "RulesTests", dependencies: ["SkymittRules"], path: "Tests"),
  ]
)
