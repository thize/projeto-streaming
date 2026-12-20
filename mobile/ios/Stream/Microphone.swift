import AVFoundation

final class Microphone {
    private let engine = AVAudioEngine()
    private var pending = [Int16]()
    private var active = false

    func start(_ worker: Worker) throws {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playAndRecord, mode: .voiceChat, options: [.defaultToSpeaker])
        var started = false
        defer {
            if !started {
                if active { stop() }
                else { try? session.setCategory(.playback) }
            }
        }
        try session.setActive(true)
        let input = engine.inputNode
        let src = input.outputFormat(forBus: 0)
        guard src.sampleRate > 0,
              let dst = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 48000, channels: 1, interleaved: false),
              let convert = AVAudioConverter(from: src, to: dst) else { throw CocoaError(.featureUnsupported) }
        input.installTap(onBus: 0, bufferSize: 480, format: src) { [weak self, weak worker] data, _ in
            guard let self, let worker else { return }
            let frames = AVAudioFrameCount(ceil(Double(data.frameLength)*48000/src.sampleRate)) + 64
            guard let out = AVAudioPCMBuffer(pcmFormat: dst, frameCapacity: frames) else { return }
            var supplied = false
            let status = convert.convert(to: out, error: nil) { _, flag in
                if supplied { flag.pointee = .noDataNow; return nil }
                supplied = true
                flag.pointee = .haveData
                return data
            }
            guard status != .error, let values = out.int16ChannelData else { return }
            self.pending.append(contentsOf: UnsafeBufferPointer(start: values[0], count: Int(out.frameLength)))
            var used = 0
            self.pending.withUnsafeBufferPointer { pcm in
                while used + 240 <= pcm.count {
                    stream_voice(worker.ptr, pcm.baseAddress! + used)
                    used += 240
                }
            }
            self.pending.removeFirst(used)
        }
        active = true
        try engine.start()
        started = true
    }

    func stop() {
        guard active else { return }
        active = false
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        try? AVAudioSession.sharedInstance().setCategory(.playback)
    }
    deinit { stop() }
}
