import Foundation
import ScreenCaptureKit
import AVFoundation
import VideoToolbox
import CoreGraphics

enum CaptureError: Error { case permission, display, application, encoder(OSStatus) }

final class Capture: NSObject, SCStreamOutput, SCStreamDelegate {
    let hevc = ProcessInfo.processInfo.environment["STREAM_MAC_CODEC"] == "hevc"
    let ten = ProcessInfo.processInfo.environment["STREAM_MAC_TEN"] == "1"
    let rawFraming = ProcessInfo.processInfo.environment["STREAM_RAW_FRAMING"] == "1"
    private var wroteRawHeader = false
    private var forceNextKeyFrame = false
    // Frames, commands and everything below run on this queue.
    let queue = DispatchQueue(label: "screen", qos: .userInteractive)
    private var last: (image: CVPixelBuffer, stamp: CMTime, at: Double)?
    private var interval = 1.0 / 60
    private var commands: DispatchSourceRead?
    private var failure: Error?
    #if STREAM_ENCODER_TEST
    private(set) var encoded = 0
    #endif
    private var encoder: VTCompressionSession?
    private let prefix = Data([0,0,0,1])
    private let output = FileHandle.standardOutput
    func configure(_ width: Int, _ height: Int, _ fps: Int, _ kbps: Int) throws {
        let options = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: true] as CFDictionary
        let status = VTCompressionSessionCreate(allocator: nil, width: Int32(width), height: Int32(height),
            codecType: hevc ? kCMVideoCodecType_HEVC : kCMVideoCodecType_H264, encoderSpecification: options, imageBufferAttributes: nil,
            compressedDataAllocator: nil, outputCallback: nil, refcon: nil, compressionSessionOut: &encoder)
        guard status == noErr, let encoder else { throw CaptureError.encoder(status) }
        var properties: [CFString:Any] = [
            kVTCompressionPropertyKey_RealTime: true,
            kVTCompressionPropertyKey_AllowFrameReordering: false,
            kVTCompressionPropertyKey_MaxFrameDelayCount: 0,
            kVTCompressionPropertyKey_MaxKeyFrameInterval: rawFraming ? fps * 10 : fps,
            kVTCompressionPropertyKey_ExpectedFrameRate: fps,
            kVTCompressionPropertyKey_AverageBitRate: kbps * 1000
        ]
        if hevc {
            properties[kVTCompressionPropertyKey_ProfileLevel] = ten ? kVTProfileLevel_HEVC_Main10_AutoLevel : kVTProfileLevel_HEVC_Main_AutoLevel
        }
        if hevc && ten && ProcessInfo.processInfo.environment["STREAM_MAC_HDR"] == "1" {
            properties[kVTCompressionPropertyKey_ColorPrimaries] = kCVImageBufferColorPrimaries_ITU_R_2020
            properties[kVTCompressionPropertyKey_TransferFunction] = kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ
            properties[kVTCompressionPropertyKey_YCbCrMatrix] = kCVImageBufferYCbCrMatrix_ITU_R_2020
        }
        interval = 1 / Double(fps)
        let code = VTSessionSetProperties(encoder, propertyDictionary: properties as CFDictionary)
        guard code == noErr else { throw CaptureError.encoder(code) }
    }
    func stream(_ stream: SCStream, didStopWithError error: Error) {
        let desc = "\(error)"
        let token = desc.localizedCaseInsensitiveContains("permission") || desc.localizedCaseInsensitiveContains("declined")
            ? "permission_denied"
            : "stream_stopped"
        FileHandle.standardError.write(Data("CAPTURE_ERROR=\(token)\nCaptura interrompida: \(error)\n".utf8))
        exit(1)
    }
    private let audioPipe = FileHandle(fileDescriptor: 0, closeOnDealloc: false)
    private func audio(_ sample: CMSampleBuffer) {
        guard sample.isValid, let format = sample.formatDescription?.audioStreamBasicDescription,
              format.mSampleRate == 48000, format.mChannelsPerFrame == 2,
              format.mFormatID == kAudioFormatLinearPCM, format.mBitsPerChannel == 32,
              format.mFormatFlags & kAudioFormatFlagIsFloat != 0 else { exit(7) }
        do {
            try sample.withAudioBufferList { buffers, _ in
                let frames = sample.numSamples
                guard frames > 0 else { return }
                if buffers.count == 1, let ptr = buffers[0].mData, Int(buffers[0].mDataByteSize) >= frames*8 {
                    try audioPipe.write(contentsOf: Data(bytes: ptr, count: frames*8))
                } else if buffers.count == 2, let l = buffers[0].mData, let r = buffers[1].mData,
                          Int(min(buffers[0].mDataByteSize,buffers[1].mDataByteSize)) >= frames*4 {
                    var pcm = [Float](repeating:0,count:frames*2)
                    for i in 0..<frames {
                        pcm[2*i] = l.load(fromByteOffset:4*i,as:Float.self)
                        pcm[2*i+1] = r.load(fromByteOffset:4*i,as:Float.self)
                    }
                    try pcm.withUnsafeBytes { try audioPipe.write(contentsOf: Data($0)) }
                } else { exit(7) }
            }
        } catch { exit(8) }
    }
    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        if type == .audio { audio(sample); return }
        guard type == .screen, sample.isValid, let image = sample.imageBuffer else { return }
        encode(image, timestamp: sample.presentationTimeStamp)
    }
    func encode(_ image: CVPixelBuffer, timestamp: CMTime) {
        guard let encoder else { return }
        last = (image, timestamp, ProcessInfo.processInfo.systemUptime)
        #if STREAM_ENCODER_TEST
        encoded += 1
        #endif
        var frameProps: CFDictionary? = nil
        if forceNextKeyFrame {
            forceNextKeyFrame = false
            frameProps = [kVTEncodeFrameOptionKey_ForceKeyFrame: true] as CFDictionary
        }
        let result = VTCompressionSessionEncodeFrame(encoder, imageBuffer: image,
            presentationTimeStamp: timestamp, duration: .invalid,
            frameProperties: frameProps, infoFlagsOut: nil) { [weak self] error, _, frame in
                if error != noErr { exit(1) }
                if let frame { self?.write(frame) }
            }
        if result != noErr { exit(1) }
    }
    // A still screen gives no new frames, so the last one is encoded again when none came in time.
    private func serveKeyFrame() {
        guard forceNextKeyFrame, let last else { return }
        let wait = last.at + 1.5 * interval - ProcessInfo.processInfo.systemUptime
        guard wait <= 0 else {
            queue.asyncAfter(deadline: .now() + wait) { [weak self] in self?.serveKeyFrame() }
            return
        }
        encode(last.image, timestamp: CMTimeAdd(last.stamp, CMTime(value: 1, timescale: last.stamp.timescale)))
    }
    func listen(maximum: Int) {
        let source = DispatchSource.makeReadSource(fileDescriptor: 0, queue: queue)
        source.setEventHandler { [weak self] in
            guard let self else { return }
            var byte: UInt8 = 0
            // The parent is gone: this would fire without end.
            if recv(0, &byte, 1, MSG_PEEK | MSG_DONTWAIT) == 0 { commands?.cancel(); return }
            do { try updateBudget(maximum: maximum) } catch { failure = error; commands?.cancel() }
        }
        commands = source
        source.resume()
    }
    func check() throws { if let failure = queue.sync(execute: { failure }) { throw failure } }
    // The parent's Unix socket carries stereo PCM out and network budget/IDR updates in.
    func updateBudget(maximum: Int) throws {
        while true {
            var word: UInt32 = 0
            let available = recv(0, &word, 4, MSG_PEEK | MSG_DONTWAIT)
            if available < 4 { return }
            guard recv(0, &word, 4, MSG_DONTWAIT) == 4, let encoder else { throw CaptureError.display }
            let val = UInt32(bigEndian: word)
            if val == UInt32.max {
                forceNextKeyFrame = true
                serveKeyFrame()
                continue
            }
            let kbps = Int(val)
            guard (500...maximum).contains(kbps) else { continue }
            let result = VTSessionSetProperty(encoder, key:kVTCompressionPropertyKey_AverageBitRate, value:NSNumber(value:kbps*1000))
            if result != noErr { throw CaptureError.encoder(result) }
            FileHandle.standardError.write(Data("video_kbps=\(kbps)\n".utf8))
        }
    }
    func finish() throws {
        guard let encoder else { return }
        let status = VTCompressionSessionCompleteFrames(encoder, untilPresentationTimeStamp: .invalid)
        VTCompressionSessionInvalidate(encoder)
        if status != noErr { throw CaptureError.encoder(status) }
    }
    private func write(_ frame: CMSampleBuffer) {
        guard let fmt = frame.formatDescription, let block = frame.dataBuffer else { return }
        let attachments = CMSampleBufferGetSampleAttachmentsArray(frame, createIfNecessary: false) as? [[CFString:Any]]
        let key = attachments?.first?[kCMSampleAttachmentKey_NotSync] as? Bool != true
        var header: Int32 = 0
        var frameData = Data()
        for i in 0..<(hevc ? 3 : 2) {
            var parameter: UnsafePointer<UInt8>?
            var size = 0
            let result = hevc ? CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(fmt, parameterSetIndex:i,
                parameterSetPointerOut:&parameter, parameterSetSizeOut:&size,
                parameterSetCountOut:nil, nalUnitHeaderLengthOut:&header) :
                CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt, parameterSetIndex: i,
                parameterSetPointerOut: &parameter, parameterSetSizeOut: &size,
                parameterSetCountOut: nil, nalUnitHeaderLengthOut: &header)
            guard result == noErr, let parameter else { return }
            if key {
                frameData.append(prefix)
                frameData.append(Data(bytes: parameter, count: size))
            }
        }
        guard header == 4 else { exit(1) }
        var data = Data(count: CMBlockBufferGetDataLength(block))
        let n = data.count
        guard n >= 4, data.withUnsafeMutableBytes({ (ptr: UnsafeMutableRawBufferPointer) in
            CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: n, destination: ptr.baseAddress!)
        }) == noErr else { return }
        var i = 0
        while i + 4 <= n {
            let length = data[i..<(i+4)].reduce(0) { ($0 << 8) | Int($1) }
            guard length > 0, length <= n-i-4 else { return }
            data.replaceSubrange(i..<(i+4), with: prefix)
            i += 4 + length
        }
        if i == n {
            frameData.append(data)
            if rawFraming {
                if !wroteRawHeader {
                    wroteRawHeader = true
                    var hdr = Data("R1FR".utf8)
                    hdr.append(hevc ? 2 : 1)
                    output.write(hdr)
                }
                var lenLE = UInt32(frameData.count).littleEndian
                output.write(Data(bytes: &lenLE, count: 4))
            }
            output.write(frameData)
        }
    }
}

#if STREAM_ENCODER_TEST
extension Capture {
    func encoderBitrate() throws -> Int {
        guard let encoder else { throw CaptureError.display }
        var value: Unmanaged<CFTypeRef>?
        let status = VTSessionCopyProperty(encoder, key:kVTCompressionPropertyKey_AverageBitRate,
                                           allocator:nil, valueOut:&value)
        guard status == noErr, let number = value?.takeRetainedValue() as? NSNumber else { throw CaptureError.encoder(status) }
        return number.intValue
    }
}
#endif

#if !STREAM_ENCODER_TEST
@main struct ScreenHost {
    static func main() async {
        if CommandLine.arguments.count == 2 && CommandLine.arguments[1] == "--check-permissions" {
            let granted = CGPreflightScreenCaptureAccess()
            print("screen_recording=\(granted ? 1 : 0)")
            exit(granted ? 0 : 2)
        }
        do { try await run() }
        catch let capErr as CaptureError {
            let token: String
            switch capErr {
            case .permission: token = "permission_denied"
            case .display: token = "display_unavailable"
            case .application: token = "application_unavailable"
            case .encoder(let st): token = "encoder_failed status=\(st)"
            }
            FileHandle.standardError.write(Data("CAPTURE_ERROR=\(token)\nCaptura indisponível: \(capErr)\n".utf8))
            exit(1)
        }
        catch {
            let desc = "\(error)"
            let token = desc.localizedCaseInsensitiveContains("permission") || desc.localizedCaseInsensitiveContains("declined") || desc.localizedCaseInsensitiveContains("TCC")
                ? "permission_denied"
                : "capture_failed"
            FileHandle.standardError.write(Data("CAPTURE_ERROR=\(token)\nCaptura indisponível: \(error)\n".utf8))
            exit(1)
        }
    }

    static func run() async throws {
        guard CommandLine.arguments.count == 4, let id = Int(CommandLine.arguments[1]),
              let rawFps = Int(CommandLine.arguments[2]), let rawRate = Int(CommandLine.arguments[3]),
              rawFps > 0, rawRate > 0 else { throw CaptureError.display }
        let fps = min(max(rawFps, 10), 240)
        let rate = min(max(rawRate, 500), 500_000)
        if fps != rawFps || rate != rawRate {
            FileHandle.standardError.write(Data("capture_clamped fps=\(fps) rate=\(rate) requested_fps=\(rawFps) requested_rate=\(rawRate)\n".utf8))
        }
        guard CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() else { throw CaptureError.permission }
        let environment = ProcessInfo.processInfo.environment
        let wantVirtual = environment["STREAM_VIRTUAL_DISPLAY"] == "1" && environment["STREAM_MAC_APP"] == nil
        var virtualDisplay: StreamVirtualDisplay?
        defer { virtualDisplay?.invalidate() }
        var requestedMaxW: Int? = try environment["STREAM_MAX_WIDTH"].map { raw in
            guard let width = Int(raw), (640...7680).contains(width) else { throw CaptureError.display }
            return width
        }
        var requestedMaxH: Int? = try environment["STREAM_MAX_HEIGHT"].map { raw in
            guard let height = Int(raw), (360...4320).contains(height) else { throw CaptureError.display }
            return height
        }
        var content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
        var displays = content.displays.sorted { $0.displayID < $1.displayID }
        var chosenVirtual: SCDisplay?
        if wantVirtual && StreamVirtualDisplay.isAvailable() {
            let vw = max(640, min(5120, (requestedMaxW ?? 1920) & ~1))
            let vh = max(360, min(2880, (requestedMaxH ?? 1080) & ~1))
            if let vdisp = StreamVirtualDisplay(width: UInt(vw), height: UInt(vh), refreshRate: Double(fps), hiDPI: false, name: "Stream Virtual Display") {
                virtualDisplay = vdisp
                let targetID = vdisp.displayID
                for _ in 0..<20 {
                    content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
                    displays = content.displays.sorted { $0.displayID < $1.displayID }
                    if let found = displays.first(where: { $0.displayID == targetID }) {
                        chosenVirtual = found
                        break
                    }
                    try await Task.sleep(nanoseconds: 100_000_000)
                }
                if chosenVirtual == nil {
                    FileHandle.standardError.write(Data("Monitor virtual não apareceu no ScreenCaptureKit; usando tela física.\n".utf8))
                    virtualDisplay?.invalidate()
                    virtualDisplay = nil
                }
            } else {
                FileHandle.standardError.write(Data("Não foi possível criar Monitor Virtual; usando tela física.\n".utf8))
            }
        }
        guard !displays.isEmpty else { throw CaptureError.display }
        let display: SCDisplay
        if let chosenVirtual {
            display = chosenVirtual
            // Virtual display is already sized to target resolution.
            requestedMaxW = nil
            requestedMaxH = nil
        } else if let value = environment["STREAM_MAC_DISPLAY"], let number = UInt32(value), let chosen = displays.first(where: { $0.displayID == number }) {
            display = chosen
        } else {
            guard displays.indices.contains(id) else { throw CaptureError.display }
            display = displays[id]
        }
        let filter: SCContentFilter
        if let value = environment["STREAM_MAC_APP"] {
            guard let pid = Int32(value), pid > 1,
                  let app = content.applications.first(where: { $0.processID == pid }) else { throw CaptureError.application }
            filter = SCContentFilter(display: display, including: [app], exceptingWindows: [])
        } else {
            filter = SCContentFilter(display: display, excludingWindows: [])
        }
        let capture = Capture()
        let hdr = capture.hevc && capture.ten && environment["STREAM_MAC_HDR"] == "1"
        let config: SCStreamConfiguration
        if hdr {
            guard #available(macOS 15.0, *) else { throw CaptureError.display }
            config = SCStreamConfiguration(preset: .captureHDRStreamCanonicalDisplay)
            config.colorSpaceName = CGColorSpace.itur_2100_PQ
            config.pixelFormat = kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
        } else { config = SCStreamConfiguration() }
        let mode = CGDisplayCopyDisplayMode(display.displayID)
        config.width = (mode?.pixelWidth ?? display.width) & ~1
        config.height = (mode?.pixelHeight ?? display.height) & ~1
        let maxW = requestedMaxW
        let maxH = requestedMaxH
        var scaleFactor = 1.0
        if let maxW, config.width > maxW {
            scaleFactor = min(scaleFactor, Double(maxW) / Double(config.width))
        }
        if let maxH, config.height > maxH {
            scaleFactor = min(scaleFactor, Double(maxH) / Double(config.height))
        }
        if scaleFactor < 1.0 {
            config.width = max(2, Int(Double(config.width) * scaleFactor) & ~1)
            config.height = max(2, Int(Double(config.height) * scaleFactor) & ~1)
        }
        config.capturesAudio = environment["STREAM_MAC_APP"] == nil && environment["STREAM_LOOPBACK"] == "1"
        if config.capturesAudio {
            config.sampleRate = 48000
            config.channelCount = 2
            config.excludesCurrentProcessAudio = true
        }
        config.minimumFrameInterval = CMTime(value: 1, timescale: Int32(fps))
        // One more than usual: the last frame is kept for a keyframe on a still screen.
        config.queueDepth = 4
        if !hdr { config.pixelFormat = capture.ten ? kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange : kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange }
        if !hdr { config.colorSpaceName = CGColorSpace.sRGB }
        try capture.configure(config.width, config.height, fps, rate)
        let stream = SCStream(filter: filter,
                              configuration: config, delegate: capture)
        try stream.addStreamOutput(capture, type: .screen, sampleHandlerQueue: capture.queue)
        if config.capturesAudio {
            try stream.addStreamOutput(capture, type: .audio, sampleHandlerQueue: DispatchQueue(label:"audio"))
        }
        var deadline = Double.infinity
        if let raw = ProcessInfo.processInfo.environment["STREAM_LIMIT"] {
            guard let seconds = Int(raw), (1...86400).contains(seconds) else { throw CaptureError.display }
            deadline = Double(seconds)
        }
        if environment["STREAM_ADAPT"] == "1" || capture.rawFraming { capture.listen(maximum: rate) }
        try await stream.startCapture()
        // The host's input helper positions the pointer on this display.
        FileHandle.standardError.write(Data("capture_display=\(display.displayID)\n".utf8))
        let start = ProcessInfo.processInfo.systemUptime
        while CGPreflightScreenCaptureAccess() && ProcessInfo.processInfo.systemUptime - start < deadline {
            try capture.check()
            try await Task.sleep(nanoseconds: 250_000_000)
        }
        try await stream.stopCapture()
        try capture.queue.sync { try capture.finish() }
        guard CGPreflightScreenCaptureAccess() else { throw CaptureError.permission }
    }
}
#endif
