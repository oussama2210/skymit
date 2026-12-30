import AVFoundation
import ExpoModulesCore
import UIKit

/// The only door between the screens in React Native and the part that works,
/// with the same names as on Android. The key never goes through it.
public class AgentModule: Module {
  public func definition() -> ModuleDefinition {
    Name("SkymittAgent")
    Events("onChange")

    OnStartObserving {
      Task { @MainActor in
        Conductor.shared.onState = { [weak self] state in self?.sendEvent("onChange", state.forScreens) }
      }
    }
    OnStopObserving {
      Task { @MainActor in Conductor.shared.onState = nil }
    }

    Function("setup") { () -> [String: Any] in
      ["isAllowed": true, "hasKey": Settings.hasKey, "mode": Settings.mode, "talks": Settings.talks]
    }
    Function("setMode") { (mode: String) in Settings.mode = mode }
    Function("setTalks") { (talks: Bool) in Settings.talks = talks }
    Function("deleteKey") { Settings.deleteKey() }

    AsyncFunction("canHear") { AVAudioSession.sharedInstance().recordPermission == .granted }
    AsyncFunction("askToHear") { (promise: Promise) in
      AVAudioSession.sharedInstance().requestRecordPermission { promise.resolve($0) }
    }

    AsyncFunction("state") { @MainActor in Conductor.shared.state.forScreens }
    AsyncFunction("begin") { @MainActor in Conductor.shared.begin() }
    AsyncFunction("end") { @MainActor in Conductor.shared.end() }
    AsyncFunction("stop") { @MainActor in Conductor.shared.stop() }
    AsyncFunction("endTalk") { @MainActor in Conductor.shared.endTalk() }
    AsyncFunction("listen") { @MainActor in Conductor.shared.listen() }
    AsyncFunction("ask") { (wish: String) async in await Conductor.shared.ask(wish) }

    // Only on Android there are steps in other apps that could be kept.
    Function("kept") { [String]() }
    AsyncFunction("keep") {}
    AsyncFunction("again") { (_: String) in }
    Function("forget") { (_: String) in }

    View(KeyField.self) {
      Events("onResult")
    }
  }
}

/// The field for the Gemini key. It belongs to Swift, so the key never reaches
/// JavaScript. The screens only learn if Google accepted it.
final class KeyField: ExpoView, UITextFieldDelegate {
  let onResult = EventDispatcher()
  private let field = UITextField()

  required init(appContext: AppContext? = nil) {
    super.init(appContext: appContext)
    field.isSecureTextEntry = true
    field.borderStyle = .roundedRect
    field.autocorrectionType = .no
    field.autocapitalizationType = .none
    field.returnKeyType = .done
    field.placeholder = "Gemini"
    field.delegate = self
    addSubview(field)
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    field.frame = bounds
  }

  func textFieldShouldReturn(_ field: UITextField) -> Bool {
    field.resignFirstResponder()
    let key = (field.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    guard !key.isEmpty else { return true }
    onResult(["result": "checking"])
    Task { @MainActor in
      let problem = await Live.problemWith(key: key)
      switch problem {
      case nil: Settings.saveKey(key); field.text = nil; onResult(["result": "saved"])
      // A key that is only used up today is still the right one.
      case .noQuota: Settings.saveKey(key); field.text = nil; onResult(["result": "usedUp"])
      case .wrongKey: onResult(["result": "wrong"])
      case .noConnection, .ended: onResult(["result": "offline"])
      case .refused: onResult(["result": "refused"])
      }
    }
    return true
  }
}
