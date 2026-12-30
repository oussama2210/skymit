import Foundation

enum LiveProblem { case noConnection, wrongKey, noQuota, ended, refused(String) }

struct LiveCall {
  let id: String
  let name: String
  let args: [String: Any]
}

enum LiveEvent {
  case ready
  case heard(String)
  case said(String)
  case voice(Data)
  case call(LiveCall)
  case cancelled(Set<String>)
  /// The user spoke while the AI did.
  case interrupted
  case turnOver
  case gone(LiveProblem)
}

/// One conversation with Gemini Live, the same as on Android. The protocol is
/// described at https://ai.google.dev/api/live.
@MainActor
final class Live {
  /// The user liked it on Windows. Another one needs the user's yes.
  static let model = "gemini-live-1"
  private static let host = "generativelanguage.googleapis.com"
  private static let path = "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
  /// In tokens. Longer conversations get slow and expensive.
  private static let longestTalk = 60_000

  private(set) var isGone = false
  /// Google said that it will close the connection, or the conversation got long.
  private(set) var isWorn = false
  private let socket: URLSessionWebSocketTask
  private let onEvent: (Live, LiveEvent) -> Void
  private var isReady = false
  private var waiting: [String] = []

  init(key: String, instructions: String, onEvent: @escaping (Live, LiveEvent) -> Void) {
    var request = URLRequest(url: URL(string: "wss://\(Self.host)\(Self.path)")!)
    // Never in the address, because addresses end up in messages and logs.
    request.setValue(key, forHTTPHeaderField: "x-goog-api-key")
    socket = URLSession.shared.webSocketTask(with: request)
    socket.maximumMessageSize = 16 * 1024 * 1024
    self.onEvent = onEvent
    socket.resume()
    post(Self.setup(instructions))
    Task { await receive() }
  }

  func close() {
    isGone = true
    socket.cancel(with: .normalClosure, reason: nil)
  }

  /// What the user does not say aloud. With `isOver`, the AI answers it.
  func say(_ text: String, isOver: Bool = true) {
    let turn: [String: Any] = ["role": "user", "parts": [["text": text]]]
    send(["clientContent": ["turns": [turn], "turnComplete": isOver]])
  }

  func hear(_ sound: Data) {
    let audio = ["mimeType": "audio/pcm;rate=16000", "data": sound.base64EncodedString()]
    send(["realtimeInput": ["audio": audio]])
  }

  func endOfSound() { send(["realtimeInput": ["audioStreamEnd": true]]) }

  /// With `isQuiet`, the AI says nothing about it.
  func answer(_ call: LiveCall, _ result: String, isQuiet: Bool = false) {
    let answer: [String: Any] = [
      "id": call.id, "name": call.name, "response": ["result": result], "scheduling": isQuiet ? "SILENT" : "INTERRUPT",
    ]
    send(["toolResponse": ["functionResponses": [answer]]])
  }

  /// What is sent before the AI is ready waits, so no word of the user is lost.
  private func send(_ message: [String: Any]) {
    guard let text = Self.text(message) else { return }
    if isReady { post(text) } else if waiting.count < 500 { waiting.append(text) }
  }

  private func post(_ text: String) { socket.send(.string(text)) { _ in } }

  private static func text(_ message: [String: Any]) -> String? {
    (try? JSONSerialization.data(withJSONObject: message)).flatMap { String(data: $0, encoding: .utf8) }
  }

  private func receive() async {
    while !isGone {
      do {
        switch try await socket.receive() {
        case .data(let data): note(data)
        case .string(let text): note(Data(text.utf8))
        @unknown default: break
        }
      } catch {
        guard !isGone else { return }
        isGone = true
        onEvent(self, .gone(problem()))
      }
    }
  }

  private func problem() -> LiveProblem {
    switch (socket.response as? HTTPURLResponse)?.statusCode {
    case 400, 401, 403: return .wrongKey
    case 402, 429: return .noQuota
    default: break
    }
    guard let reason = socket.closeReason.flatMap({ String(data: $0, encoding: .utf8) })?.lowercased() else {
      return isReady ? .ended : .noConnection
    }
    func says(_ words: String...) -> Bool { words.contains(where: reason.contains) }
    if says("api key", "api_key", "unauthenticated", "credential") { return .wrongKey }
    if says("quota", "billing", "rate limit", "exhausted", "credit") { return .noQuota }
    if reason.isEmpty || says("inactivity", "deadline", "session") { return .ended }
    return .refused(String(reason.prefix(200)))
  }

  private func note(_ data: Data) {
    guard let message = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
    if message["setupComplete"] != nil {
      isReady = true
      waiting.forEach(post)
      waiting = []
      onEvent(self, .ready)
    }
    if message["goAway"] != nil { isWorn = true }
    let usage = message["usageMetadata"] as? [String: Any]
    if (usage?["promptTokenCount"] as? Int ?? 0) > Self.longestTalk { isWorn = true }

    // Before the calls, because a message can have both.
    if let content = message["serverContent"] as? [String: Any] { noteContent(content) }
    if let ids = (message["toolCallCancellation"] as? [String: Any])?["ids"] as? [String] {
      onEvent(self, .cancelled(Set(ids)))
    }
    for call in (message["toolCall"] as? [String: Any])?["functionCalls"] as? [[String: Any]] ?? [] {
      let args = call["args"] as? [String: Any] ?? [:]
      onEvent(self, .call(LiveCall(id: call["id"] as? String ?? "", name: call["name"] as? String ?? "", args: args)))
    }
  }

  private func noteContent(_ content: [String: Any]) {
    func words(_ name: String) -> String { (content[name] as? [String: Any])?["text"] as? String ?? "" }
    if content["interrupted"] as? Bool == true { onEvent(self, .interrupted) }
    let (heard, said) = (words("inputTranscription"), words("outputTranscription"))
    if !heard.isEmpty { onEvent(self, .heard(heard)) }
    if !said.isEmpty { onEvent(self, .said(said)) }
    for part in (content["modelTurn"] as? [String: Any])?["parts"] as? [[String: Any]] ?? [] {
      let sound = (part["inlineData"] as? [String: Any])?["data"] as? String
      if let sound = sound.flatMap({ Data(base64Encoded: $0) }) { onEvent(self, .voice(sound)) }
    }
    // With thinking, one answer has several turns.
    if content["turnComplete"] as? Bool == true, content["interactionStatus"] as? String != "IN_PROGRESS" {
      onEvent(self, .turnOver)
    }
  }

  private static func setup(_ instructions: String) -> String {
    let tool: [String: Any] = [
      "name": "do",
      "description": "Does steps on the user's phone, in this order. The result says what changed.",
      "parameters": [
        "type": "OBJECT",
        "properties": ["steps": ["type": "ARRAY", "items": ["type": "STRING"]]],
        "required": ["steps"],
      ],
      // Else a call that waits for the user would block the conversation.
      "behavior": "NON_BLOCKING",
    ]
    let hearing: [String: Any] = ["startOfSpeechSensitivity": "START_SENSITIVITY_LOW", "silenceDurationMs": 600]
    let setup: [String: Any] = [
      "model": "models/\(model)",
      "generationConfig": ["responseModalities": ["AUDIO"]],
      "systemInstruction": ["parts": [["text": instructions]]],
      "tools": [["functionDeclarations": [tool]]],
      "inputAudioTranscription": [String: Any](),
      "outputAudioTranscription": [String: Any](),
      "realtimeInputConfig": ["automaticActivityDetection": hearing],
      "contextWindowCompression": ["slidingWindow": [String: Any]()],
    ]
    return text(["setup": setup]) ?? ""
  }

  /// Nil if Google accepts the key.
  static func problemWith(key: String) async -> LiveProblem? {
    var request = URLRequest(url: URL(string: "https://\(host)/v1beta/models?pageSize=1")!)
    request.setValue(key, forHTTPHeaderField: "x-goog-api-key")
    guard let (_, response) = try? await URLSession.shared.data(for: request) else { return .noConnection }
    switch (response as? HTTPURLResponse)?.statusCode {
    case 200: return nil
    case 429: return .noQuota
    case 400, 401, 403: return .wrongKey
    default: return .refused("")
    }
  }
}
