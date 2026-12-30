import XCTest

@testable import SkymittRules

/// The same cases as on Android, from `phone/shared/cases.json`.
final class SharedCasesTests: XCTestCase {
  private var cases: [String: [String: [String]]] = [:]

  override func setUpWithError() throws {
    let file = try XCTUnwrap(SharedFiles.url("cases"))
    cases = try JSONDecoder().decode([String: [String: [String]]].self, from: Data(contentsOf: file))
  }

  private func check<T: Equatable>(_ name: String, _ results: [String: T], _ rule: (String) -> T) throws {
    let group = try XCTUnwrap(cases[name])
    XCTAssertEqual(Set(group.keys), Set(results.keys))
    for (kind, wanted) in results {
      for text in group[kind] ?? [] { XCTAssertEqual(rule(text), wanted, "\(name): “\(text)”") }
    }
  }

  func testCases() throws {
    try check("deletes", ["yes": true, "no": false], Words.deletes)
    try check("secretField", ["yes": true, "no": false], Words.isSecretField)
    try check("showsSecret", ["yes": true, "no": false], Secrets.shows)
    try check("stop", ["yes": true, "no": false], Spoken.isStop)
    try check("end", ["yes": true, "no": false], Spoken.isEnd)
    try check("answer", ["yes": .yes, "no": .no, "unclear": .unclear], Spoken.answer)
  }
}

final class GateTests: XCTestCase {
  private let stopSwitch = StopSwitch()
  private let now: TimeInterval = 1000
  private lazy var gate = Gate(run: stopSwitch.begin())

  private func item(_ number: Int, _ name: String, _ role: Role = .button, isPassword: Bool = false) -> Item {
    Item(
      number: number, role: role, name: name, box: Box(left: 0, top: number * 100, right: 100, bottom: number * 100 + 80),
      isPassword: isPassword, canTap: true)
  }

  private lazy var screen = ScreenView(
    app: "test", appName: "Test", title: "Test", width: 1000, height: 1000,
    items: [item(1, "Send"), item(2, "Delete"), item(3, "Search", .field), item(4, "Password", .field, isPassword: true)])

  private func review(_ line: String) throws -> Verdict { gate.review(try Reader.read(line).step, screen, now: now) }

  private func permit(_ line: String) throws -> Permit {
    guard case .allowed(let permit) = try review(line) else { throw BadStep(message: "\(line) was not allowed") }
    return permit
  }

  func testOrdinaryStepsRunWithoutAQuestion() throws {
    for line in ["tap Send", "tap #1", "open Clock", "write Search = delete all", "press back", "go example.org"] {
      XCTAssertNoThrow(try permit(line), line)
    }
  }

  func testDeletingAsks() throws {
    // The AI calls it "Next", but the delete button is there.
    for line in ["tap Delete", "tap at 50,240 = Next", "tap at 900,900 = trash icon"] {
      guard case .ask = try review(line) else { return XCTFail(line) }
    }
  }

  func testSecretsAreForTheUser() throws {
    guard case .refused(_, isYourTurn: true) = try review("write Password = hunter2") else { return XCTFail() }
  }

  func testAPermissionWorksOnceAndNotTooLate() throws {
    let once = try permit("tap Send")
    XCTAssertNotNil(once.use(now: now))
    XCTAssertNil(once.use(now: now))
    XCTAssertNil(try permit("tap Send").use(now: now + Gate.startWindow + 1))
  }

  func testNothingHappensAfterAStop() throws {
    let allowed = try permit("tap Send")
    guard case .ask(let question) = try review("tap Delete") else { return XCTFail() }
    XCTAssertTrue(stopSwitch.stop())
    XCTAssertNil(allowed.use(now: now))
    XCTAssertNil(question.approve(now: now))
    _ = stopSwitch.begin()
    XCTAssertNil(allowed.use(now: now))
  }

  func testOnlyWebPagesAndKnownSteps() {
    for line in ["", "dance", "tap", "tap at 1500,3 = X", "go tel:123", "go file:///a", "go javascript:alert(1)"] {
      XCTAssertThrowsError(try Reader.read(line), line)
    }
  }
}
