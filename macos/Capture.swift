import Foundation
import ScreenCaptureKit
import AVFoundation
import VideoToolbox
import CoreGraphics

enum CaptureError: Error { case permission, display, encoder(OSStatus) }

final class Capture: NSObject, SCStreamOutput, SCStreamDelegate {
    private var encoder: VTCompressionSession?
    private let prefix = Data([0,0,0,1])
    private let output = FileHandle.standardOutput
    func configure(_ width: Int, _ height: Int, _ fps: Int, _ kbps: Int) throws {
        let options = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder: true] as CFDictionary
        let status = VTCompressionSessionCreate(allocator: nil, width: Int32(width), height: Int32(height),
            codecType: kCMVideoCodecType_H264, encoderSpecification: options, imageBufferAttributes: nil,
            compressedDataAllocator: nil, outputCallback: nil, refcon: nil, compressionSessionOut: &encoder)
        guard status == noErr, let encoder else { throw CaptureError.encoder(status) }
        let properties: [CFString:Any] = [
            kVTCompressionPropertyKey_RealTime: true,
            kVTCompressionPropertyKey_AllowFrameReordering: false,
            kVTCompressionPropertyKey_MaxKeyFrameInterval: fps,
            kVTCompressionPropertyKey_ExpectedFrameRate: fps,
            kVTCompressionPropertyKey_AverageBitRate: kbps * 1000
        ]
        let code = VTSessionSetProperties(encoder, propertyDictionary: properties as CFDictionary)
        guard code == noErr else { throw CaptureError.encoder(code) }
    }
    func stream(_ stream: SCStream, didStopWithError error: Error) {
        FileHandle.standardError.write(Data("Captura interrompida.\n".utf8))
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
        guard type == .screen, sample.isValid, let image = sample.imageBuffer, let encoder else { return }
        let result = VTCompressionSessionEncodeFrame(encoder, imageBuffer: image,
            presentationTimeStamp: sample.presentationTimeStamp, duration: .invalid,
            frameProperties: nil, infoFlagsOut: nil) { [weak self] error, _, frame in
                if error != noErr { exit(1) }
                if let frame { self?.write(frame) }
            }
        if result != noErr { exit(1) }
    }
    private func write(_ frame: CMSampleBuffer) {
        guard let fmt = frame.formatDescription, let block = frame.dataBuffer else { return }
        let attachments = CMSampleBufferGetSampleAttachmentsArray(frame, createIfNecessary: false) as? [[CFString:Any]]
        let key = attachments?.first?[kCMSampleAttachmentKey_NotSync] as? Bool != true
        var header: Int32 = 0
        for i in 0..<2 {
            var parameter: UnsafePointer<UInt8>?
            var size = 0
            guard CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt, parameterSetIndex: i,
                parameterSetPointerOut: &parameter, parameterSetSizeOut: &size,
                parameterSetCountOut: nil, nalUnitHeaderLengthOut: &header) == noErr, let parameter else { return }
            if key { output.write(prefix); output.write(Data(bytes: parameter, count: size)) }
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
        if i == n { output.write(data) }
    }
}

@main struct ScreenHost {
    static func main() async throws {
        guard CommandLine.arguments.count == 4, let id = Int(CommandLine.arguments[1]),
              let fps = Int(CommandLine.arguments[2]), let rate = Int(CommandLine.arguments[3]),
              (15...144).contains(fps), (500...100000).contains(rate) else { throw CaptureError.display }
        guard CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() else { throw CaptureError.permission }
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        let displays = content.displays.sorted { $0.displayID < $1.displayID }
        guard displays.indices.contains(id) else { throw CaptureError.display }
        let display = displays[id]
        let capture = Capture()
        let config = SCStreamConfiguration()
        let mode = CGDisplayCopyDisplayMode(display.displayID)
        config.width = (mode?.pixelWidth ?? display.width) & ~1
        config.height = (mode?.pixelHeight ?? display.height) & ~1
        config.capturesAudio = ProcessInfo.processInfo.environment["STREAM_LOOPBACK"] == "1"
        if config.capturesAudio {
            config.sampleRate = 48000
            config.channelCount = 2
            config.excludesCurrentProcessAudio = true
        }
        config.minimumFrameInterval = CMTime(value: 1, timescale: Int32(fps))
        config.queueDepth = 3
        config.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        try capture.configure(config.width, config.height, fps, rate)
        let stream = SCStream(filter: SCContentFilter(display: display, excludingWindows: []),
                              configuration: config, delegate: capture)
        try stream.addStreamOutput(capture, type: .screen, sampleHandlerQueue: DispatchQueue(label: "screen"))
        if config.capturesAudio {
            try stream.addStreamOutput(capture, type: .audio, sampleHandlerQueue: DispatchQueue(label:"audio"))
        }
        try await stream.startCapture()
        while CGPreflightScreenCaptureAccess() { try await Task.sleep(nanoseconds: 500_000_000) }
        try await stream.stopCapture()
        throw CaptureError.permission
    }
}

