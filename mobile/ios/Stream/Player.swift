import AVFoundation
import MetalKit
import SwiftUI
import VideoToolbox

// Only retain the newest decoded surface, even when the display is slower.
final class Player: NSObject, MTKViewDelegate {
    private var session: VTDecompressionSession?
    private var format: CMVideoFormatDescription?
    private var vps = Data(), sps = Data(), pps = Data()
    static var supportsHEVC: Bool {
        #if DEBUG && targetEnvironment(simulator)
        if let override = ProcessInfo.processInfo.environment["STREAM_TEST_HEVC"] { return override == "1" }
        #endif
        return VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)
    }
    private var index: Int64 = 0
    // Decoding has its own queue so the network loop, which also sends the input, never
    // waits for it. It owns the session, the format and the parameter sets.
    private let decodeQueue = DispatchQueue(label: "local.stream.decode", qos: .userInteractive)
    private var backlog = DecodeBacklog()
    private let lock = NSLock()
    private var generation: UInt64 = 0
    private var lastDrawn: UInt64?
    private var lastSize = CGSize.zero
    private weak var lastView: MTKView?
    private let colorSpace = CGColorSpaceCreateDeviceRGB()
    private var latestCodec = ""
    private var latest: CVPixelBuffer?
    private let context: CIContext
    let device: MTLDevice
    private let queue: MTLCommandQueue
    private let audio = AVAudioEngine()
    private let node = AVAudioPlayerNode()
    private let pcm = AVAudioFormat(standardFormatWithSampleRate: 48000, channels: 2)!
    private let slots = DispatchSemaphore(value: 16)
    private let soundQueue = DispatchQueue(label: "local.stream.playback", qos: .userInitiated)
    private var paused = false
    private var stats = PlaybackStats()
    var completedFrameCount: Int { lock.withLock { stats.frames } }
    var playbackSummary: String {
        let snapshot = lock.withLock { stats }
        return snapshot.summary(at: ProcessInfo.processInfo.systemUptime)
    }
    var overlayMetrics: PlaybackOverlayMetrics {
        let snapshot = lock.withLock { stats }
        return snapshot.overlay(at: ProcessInfo.processInfo.systemUptime)
    }
    #if DEBUG && targetEnvironment(simulator)
    private let probe = ProcessInfo.processInfo.environment["STREAM_AUDIO_PROBE"] == "1"
    private var decodedVideo = 0
    private var repeatsSkipped = 0
    private var displayRate = 0
    private var receivedFrames = 0
    private var scheduledFrames = 0
    private var signalFrames = 0
    #endif
    var dimensions: ((CGSize, String) -> Void)?
    // Asks the computer for a keyframe. Set before the session starts.
    var requestKeyframe: (() -> Void)?
    private var failure = DecodeFailure()

    override init() {
        device = MTLCreateSystemDefaultDevice()!
        context = CIContext(mtlDevice: device)
        queue = device.makeCommandQueue()!
        super.init()
        // A new session starts without the microphone.
        try? AudioSession.configure(microphone: false)
        #if DEBUG && targetEnvironment(simulator)
        if probe { node.volume = 0 }
        #endif
        audio.attach(node)
        audio.connect(node, to: audio.mainMixerNode, format: pcm)
    }

    func pauseAudio(_ value: Bool) {
        soundQueue.async { [weak self] in
            guard let self else { return }
            paused = value
            if value {
                node.stop()
                audio.stop()
            }
        }
    }

    func play(_ data: Data) {
        #if DEBUG && targetEnvironment(simulator)
        // The transport emits PCM and finishes its probe on the same worker.
        if probe { receivedFrames += data.count / 4 }
        #endif
        guard slots.wait(timeout: .now()) == .success else { return }
        soundQueue.async { [weak self, slots] in
            guard let self, !self.paused, self.schedule(data) else {
                slots.signal()
                return
            }
        }
    }

    private func schedule(_ data: Data) -> Bool {
        let count = AVAudioFrameCount(data.count / 4)
        guard count > 0, let buffer = AVAudioPCMBuffer(pcmFormat: pcm, frameCapacity: count),
              let channels = buffer.floatChannelData else { return false }
        if !audio.isRunning {
            guard (try? audio.start()) != nil else { return false }
            node.play()
        }
        buffer.frameLength = count
        data.withUnsafeBytes { raw in
            for i in 0..<Int(count) {
                for c in 0...1 {
                    channels[c][i] = Float(raw.loadUnaligned(fromByteOffset: i*4+c*2, as: Int16.self)) / 32768
                }
            }
        }
        // Bound buffers waiting for the engine, independently of device output latency.
        node.scheduleBuffer(buffer, completionCallbackType: .dataConsumed) { [slots] _ in slots.signal() }
        #if DEBUG && targetEnvironment(simulator)
        if probe {
            scheduledFrames += Int(count)
            if data.contains(where: { $0 != 0 }) { signalFrames += Int(count) }
        }
        #endif
        return true
    }

    #if DEBUG && targetEnvironment(simulator)
    func finishProbe() {
        guard probe else { return }
        let name = decodeQueue.sync {
            if let session { VTDecompressionSessionWaitForAsynchronousFrames(session) }
            return vps.isEmpty ? "H264" : "HEVC"
        }
        let (frames,stats) = lock.withLock {
            (decodedVideo,[self.stats.submitted,self.stats.completed,self.stats.errors,repeatsSkipped,displayRate])
        }
        let gpu = URL.cachesDirectory.appending(path:"stream-test-metal")
        try? stats.map(String.init).joined(separator:" ").write(to:gpu,atomically:true,encoding:.utf8)
        let video = URL.cachesDirectory.appending(path: "stream-test-video")
        try? "\(name) \(frames)".write(to: video, atomically: true, encoding: .utf8)
        soundQueue.sync {
            let path = URL.cachesDirectory.appending(path: "stream-test-pcm")
            try? "\(receivedFrames) \(scheduledFrames) \(signalFrames)".write(to: path, atomically: true, encoding: .utf8)
        }
    }
    #endif

    private func setup() -> Bool {
        guard !sps.isEmpty, !pps.isEmpty else { return false }
        var desc: CMVideoFormatDescription?
        let result = sps.withUnsafeBytes { a in pps.withUnsafeBytes { b in
            let pointers = [a.bindMemory(to: UInt8.self).baseAddress!, b.bindMemory(to: UInt8.self).baseAddress!]
            if !vps.isEmpty {
                return vps.withUnsafeBytes { v in
                    CMVideoFormatDescriptionCreateFromHEVCParameterSets(allocator: nil, parameterSetCount: 3,
                        parameterSetPointers: [v.bindMemory(to: UInt8.self).baseAddress!] + pointers,
                        parameterSetSizes: [vps.count, sps.count, pps.count], nalUnitHeaderLength: 4,
                        extensions: nil, formatDescriptionOut: &desc)
                }
            }
            return CMVideoFormatDescriptionCreateFromH264ParameterSets(allocator: nil, parameterSetCount: 2,
                parameterSetPointers: pointers,
                parameterSetSizes: [sps.count, pps.count], nalUnitHeaderLength: 4, formatDescriptionOut: &desc)
        }}
        guard result == noErr, let desc else { return false }
        if let session { VTDecompressionSessionInvalidate(session) }
        let attrs = [kCVPixelBufferMetalCompatibilityKey: true] as CFDictionary
        guard VTDecompressionSessionCreate(allocator: nil, formatDescription: desc, decoderSpecification: nil,
                imageBufferAttributes: attrs, outputCallback: nil, decompressionSessionOut: &session) == noErr else { return false }
        format = desc
        return true
    }

    private func decodeFailed(_ bytes: Data) {
        let keyframe = DecodeBacklog.isKeyframe(bytes)
        // The system can take the decoder away. The next picture opens another one.
        if keyframe { format = nil }
        if lock.withLock({ failure.failed(keyframe: keyframe) }) { requestKeyframe?() }
    }

    func decode(_ bytes: Data) {
        let (admitted, ask) = lock.withLock {
            let admitted = backlog.admit(keyframe: DecodeBacklog.isKeyframe(bytes))
            return (admitted, backlog.takeRequest())
        }
        if ask { requestKeyframe?() }
        guard admitted else { return }
        decodeQueue.async { [self] in
            if !lock.withLock({ backlog.closed }) { decodeNow(bytes) }
            lock.withLock { backlog.done() }
        }
    }

    // Frames still waiting are dropped and later ones refused.
    func stop() { lock.withLock { backlog.close() } }

    // Call after the last decode(): waits for the frame in progress and releases the decoder.
    func close() {
        stop()
        decodeQueue.sync {
            if let session { VTDecompressionSessionInvalidate(session) }
            session = nil
            format = nil
        }
    }

    private func decodeNow(_ bytes: Data) {
        var frame = Data()
        var start = 0, zeros = 0
        func nal(_ end: Int) {
            guard start > 0, end > start else { return }
            // A layer-zero VPS starts with 0x40, a reserved AVC NAL type.
            if bytes[start] == 0x40, end-start >= 3, bytes[start+1] == 1, end-start <= 4096 {
                if vps != bytes[start..<end] {
                    vps = bytes.subdata(in: start..<end)
                    sps.removeAll(); pps.removeAll(); format = nil
                }
                return
            }
            let hevc = !vps.isEmpty
            let type = hevc ? (bytes[start] >> 1) & 63 : bytes[start] & 31
            if type == (hevc ? 33 : 7), end-start <= 4096 {
                if sps != bytes[start..<end] { sps = bytes.subdata(in: start..<end); format = nil }
            } else if type == (hevc ? 34 : 8), end-start <= 4096 {
                if pps != bytes[start..<end] { pps = bytes.subdata(in: start..<end); format = nil }
            } else if hevc ? type <= 31 : (type == 1 || type == 5) {
                withUnsafeBytes(of: UInt32(end-start).bigEndian) { frame.append(contentsOf: $0) }
                frame.append(bytes[start..<end])
            }
        }
        bytes.withUnsafeBytes { raw in
            let p = raw.bindMemory(to: UInt8.self)
            for i in p.indices {
                if p[i] == 0 { zeros += 1; continue }
                if p[i] == 1 && zeros >= 2 { nal(i-zeros); start = i+1 }
                zeros = 0
            }
        }
        nal(bytes.count)
        guard !frame.isEmpty else { return }
        guard format != nil || setup(), let format, let session else { decodeFailed(bytes); return }
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: frame.count,
            blockAllocator: nil, customBlockSource: nil, offsetToData: 0, dataLength: frame.count,
            flags: 0, blockBufferOut: &block) == noErr, let block else { return }
        guard frame.withUnsafeBytes({ CMBlockBufferReplaceDataBytes(with: $0.baseAddress!, blockBuffer: block,
            offsetIntoDestination: 0, dataLength: frame.count) }) == noErr else { return }
        var sample: CMSampleBuffer?
        var timing = CMSampleTimingInfo(duration: .invalid, presentationTimeStamp: CMTime(value: index, timescale: 60), decodeTimeStamp: .invalid)
        index += 1
        guard CMSampleBufferCreateReady(allocator: nil, dataBuffer: block, formatDescription: format,
            sampleCount: 1, sampleTimingEntryCount: 1, sampleTimingArray: &timing, sampleSizeEntryCount: 1,
            sampleSizeArray: [frame.count], sampleBufferOut: &sample) == noErr, let sample else { return }
        let codec = vps.isEmpty ? "H.264" : "HEVC"
        let started = ProcessInfo.processInfo.systemUptime
        let submitted = VTDecompressionSessionDecodeFrame(session, sampleBuffer: sample, flags: [], infoFlagsOut: nil) { [weak self] status, _, image, _, _ in
            guard let self else { return }
            guard status == noErr, let image else {
                if status != noErr { self.decodeFailed(bytes) }
                return
            }
            let now = ProcessInfo.processInfo.systemUptime
            let decodeMs = max(0, (now - started) * 1000)
            self.lock.withLock {
                self.failure.decoded()
                let replaced = self.latest != nil && self.lastDrawn != self.generation
                self.generation &+= 1
                self.latest = image
                self.latestCodec = codec
                self.stats.recordDecoded(at: now, decodeMs: decodeMs, supersededPrevious: replaced)
                #if DEBUG && targetEnvironment(simulator)
                if self.probe { self.decodedVideo += 1 }
                #endif
            }
        }
        if submitted != noErr { decodeFailed(bytes) }
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {}
    private var previous = CGSize.zero
    func draw(in view: MTKView) {
        let size = view.drawableSize
        guard size.width > 0, size.height > 0 else { return }
        // Poll the display link, but only acquire a drawable when the image or viewport changes.
        let (buffer,codec,sequence,retry,available) = lock.withLock {
            (latest,latestCodec,generation,stats.retryLast,stats.hasCapacity)
        }
        guard let image = buffer else { return }
        if !retry && sequence == lastDrawn && lastView === view && size == lastSize {
            #if DEBUG && targetEnvironment(simulator)
            if probe { lock.withLock { repeatsSkipped += 1 } }
            #endif
            return
        }
        guard available, let drawable = view.currentDrawable, let command = queue.makeCommandBuffer(),
              let ticket = lock.withLock({ stats.begin(sequence) }) else { return }
        let input = CIImage(cvPixelBuffer:image)
        if previous != input.extent.size {
            previous = input.extent.size
            dimensions?(previous,codec)
        }
        let scale = min(size.width/input.extent.width, size.height/input.extent.height)
        let scaled = input.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        let centered = scaled.transformed(by: CGAffineTransform(translationX: (size.width-scaled.extent.width)/2,
            y: (size.height-scaled.extent.height)/2)).composited(over: CIImage(color: .black))
        context.render(centered, to: drawable.texture, commandBuffer: command,
            bounds: CGRect(origin: .zero, size: size), colorSpace: colorSpace)
        #if DEBUG && targetEnvironment(simulator)
        if probe { lock.withLock { displayRate = view.preferredFramesPerSecond } }
        #endif
        command.addCompletedHandler { [weak self] command in
            guard let self else { return }
            self.lock.withLock {
                self.stats.finish(ticket, success: command.status == .completed,
                                  now: ProcessInfo.processInfo.systemUptime)
            }
        }
        lastView = view
        lastSize = size
        lock.withLock { lastDrawn = sequence }
        command.present(drawable)
        command.commit()
    }
    deinit {
        if let session { VTDecompressionSessionInvalidate(session) }
        audio.stop()
    }
}
struct Surface: UIViewRepresentable {
    let player: Player
    let fps: Int
    func makeUIView(context: Context) -> MTKView {
        let view = MTKView(frame: .zero, device: player.device)
        view.framebufferOnly = false
        view.preferredFramesPerSecond = fps
        view.delegate = player
        return view
    }
    func updateUIView(_ view: MTKView, context: Context) {
        if view.preferredFramesPerSecond != fps { view.preferredFramesPerSecond = fps }
    }
}
