import AVFoundation

/// The microphone and the voice of the AI. It listens only between `open` and `close`.
@MainActor
final class Sound {
  private let engine = AVAudioEngine()
  private let player = AVAudioPlayerNode()
  private let voice = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 24_000, channels: 1, interleaved: false)!
  private let wanted = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: true)!
  private var quietAt = Date.distantPast
  private let onSound: @MainActor (Data) -> Void
  private(set) var isOpen = false

  init(onSound: @escaping @MainActor (Data) -> Void) {
    self.onSound = onSound
    engine.attach(player)
    engine.connect(player, to: engine.mainMixerNode, format: voice)
  }

  /// Also a moment longer, because the room still echoes.
  var isSpeaking: Bool { Date() < quietAt }

  func begin() throws {
    let session = AVAudioSession.sharedInstance()
    try session.setCategory(.playAndRecord, mode: .voiceChat, options: [.defaultToSpeaker, .allowBluetoothHFP])
    try session.setActive(true)
  }

  func end() {
    close()
    stopVoice()
    engine.stop()
    try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
  }

  /// False if the microphone is not allowed or somebody else has it.
  func open() -> Bool {
    if isOpen { return true }
    guard AVAudioSession.sharedInstance().recordPermission == .granted else { return false }
    let input = engine.inputNode
    let format = input.outputFormat(forBus: 0)
    guard format.sampleRate > 0, let converter = AVAudioConverter(from: format, to: wanted) else { return false }
    let wanted = wanted
    input.installTap(onBus: 0, bufferSize: 2048, format: format) { [weak self] buffer, _ in
      let room = AVAudioFrameCount(Double(buffer.frameLength) * wanted.sampleRate / format.sampleRate) + 32
      guard let small = AVAudioPCMBuffer(pcmFormat: wanted, frameCapacity: room) else { return }
      var isGiven = false
      converter.convert(to: small, error: nil) { _, status in
        status.pointee = isGiven ? .noDataNow : .haveData
        defer { isGiven = true }
        return isGiven ? nil : buffer
      }
      guard small.frameLength > 0, let samples = small.int16ChannelData else { return }
      let sound = Data(bytes: samples[0], count: Int(small.frameLength) * 2)
      Task { @MainActor in
        guard let self, self.isOpen else { return }
        self.onSound(sound)
      }
    }
    do {
      try start()
      isOpen = true
    } catch {
      input.removeTap(onBus: 0)
    }
    return isOpen
  }

  func close() {
    guard isOpen else { return }
    isOpen = false
    engine.inputNode.removeTap(onBus: 0)
  }

  func play(_ sound: Data) {
    let count = sound.count / 2
    guard count > 0, let buffer = AVAudioPCMBuffer(pcmFormat: voice, frameCapacity: AVAudioFrameCount(count)),
      let samples = buffer.floatChannelData, (try? start()) != nil
    else { return }
    buffer.frameLength = AVAudioFrameCount(count)
    sound.withUnsafeBytes { bytes in
      for i in 0..<count {
        let value = Int16(littleEndian: bytes.loadUnaligned(fromByteOffset: i * 2, as: Int16.self))
        samples[0][i] = Float(value) / 32_768
      }
    }
    let echo = 0.35
    quietAt = max(quietAt.addingTimeInterval(-echo), Date()).addingTimeInterval(Double(count) / voice.sampleRate + echo)
    player.scheduleBuffer(buffer)
    player.play()
  }

  /// Quiet at once.
  func stopVoice() {
    quietAt = .distantPast
    player.stop()
  }

  private func start() throws {
    guard !engine.isRunning else { return }
    engine.prepare()
    try engine.start()
  }
}
