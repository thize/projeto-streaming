import Foundation
import CoreMedia
import CoreVideo
import Darwin

// Only generated NV12 frames are passed to the production VideoToolbox encoder.
@main struct EncoderTest {
    static let width = 640, height = 360
    static func frame(_ i: Int) throws -> CVPixelBuffer {
        var pixel: CVPixelBuffer?
        let attributes = [kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary] as CFDictionary
        let rc = CVPixelBufferCreate(nil,width,height,kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                                     attributes,&pixel)
        guard rc == kCVReturnSuccess, let pixel,
              CVPixelBufferLockBaseAddress(pixel,[]) == kCVReturnSuccess else { throw CaptureError.encoder(rc) }
        defer { CVPixelBufferUnlockBaseAddress(pixel,[]) }
        for plane in 0..<2 {
            guard let base = CVPixelBufferGetBaseAddressOfPlane(pixel,plane) else { throw CaptureError.display }
            let stride = CVPixelBufferGetBytesPerRowOfPlane(pixel,plane)
            for y in 0..<CVPixelBufferGetHeightOfPlane(pixel,plane) {
                let row = base.advanced(by:y*stride)
                if plane == 0 {
                    memset(row,Int32(16 + (y+i*3)%170),stride)
                    memset(row.advanced(by:(i*7)%(width-64)),235,64)
                } else { memset(row,128,stride) }
            }
        }
        return pixel
    }

    static func run() throws {
        var sockets = [Int32](repeating:-1,count:2)
        guard socketpair(AF_UNIX,SOCK_STREAM,0,&sockets) == 0,
              dup2(sockets[0],STDIN_FILENO) == STDIN_FILENO else { throw CaptureError.display }
        if sockets[0] != STDIN_FILENO { close(sockets[0]) }
        let writer = FileHandle(fileDescriptor:sockets[1], closeOnDealloc:true)
        let capture = Capture()
        try capture.configure(width,height,30,8000)
        func verify(_ kbps: Int) throws {
            let actual = try capture.encoderBitrate()
            guard actual == kbps*1000 else { throw CaptureError.encoder(-1) }
            FileHandle.standardError.write(Data("readback_bps=\(actual)\n".utf8))
        }
        try verify(8000)
        let budgets: [Int:(UInt32,Int)] = [15:(6400,6400),30:(9000,6400),45:(7200,7200),60:(8000,8000)]
        for i in 0..<75 {
            if let (requested,expected) = budgets[i] {
                var value = requested.bigEndian
                let bytes = withUnsafeBytes(of:&value) { Data($0) }
                if i == 15 {
                    try writer.write(contentsOf:bytes.prefix(2))
                    try capture.updateBudget(maximum:8000)
                    try verify(8000)
                    try writer.write(contentsOf:bytes.suffix(2))
                } else { try writer.write(contentsOf:bytes) }
                try capture.updateBudget(maximum:8000)
                try verify(expected)
            }
            try autoreleasepool {
                capture.encode(try frame(i),timestamp:CMTime(value:Int64(i),timescale:30))
            }
            usleep(33333)
        }
        try still(capture, writer)
        try capture.finish()
    }

    // Nothing moves any more: a keyframe request still brings one picture, and only one.
    static func still(_ capture: Capture, _ writer: FileHandle) throws {
        capture.listen(maximum:8000)
        let before = capture.queue.sync { capture.encoded }
        try writer.write(contentsOf:Data([255,255,255,255]))
        usleep(200_000)
        let after = capture.queue.sync { capture.encoded }
        try capture.check()
        guard after == before + 1 else { throw CaptureError.encoder(OSStatus(after - before)) }
        FileHandle.standardError.write(Data("still_keyframes=\(after - before)\n".utf8))
    }

    static func main() {
        do { try run() }
        catch { FileHandle.standardError.write(Data("Encoder test failed: \(error)\n".utf8)); exit(1) }
    }
}
