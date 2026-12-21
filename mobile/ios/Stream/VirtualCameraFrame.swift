import Foundation

// Pure-Swift validation, JPEG quality stepping, and consent/rate gating for virtual camera frames.
// Kept free of UIKit/AVFoundation imports so swiftc can test it directly on macOS.

enum VirtualCameraFrame {
    static let width = 640
    static let height = 360
    static let minBytes = 4
    static let maxBytes = 65535
    static let minInterval: Double = 0.1
    static let qualities: [Double] = [0.72, 0.45, 0.20]

    static func isValidJPEG(_ data: Data) -> Bool {
        guard (minBytes...maxBytes).contains(data.count) else { return false }
        let start = data.startIndex
        return data[start] == 0xFF && data[data.index(after: start)] == 0xD8
    }

    static func selectQuality(_ compress: (Double) -> Data?) -> Data? {
        for quality in qualities {
            if let data = compress(quality), isValidJPEG(data) {
                return data
            }
        }
        return nil
    }
}

struct VirtualCameraGate: Equatable {
    private(set) var allowed: Bool
    let minInterval: Double
    private var lastSent: Double?

    init(allowed: Bool = false, minInterval: Double = VirtualCameraFrame.minInterval) {
        self.allowed = allowed
        self.minInterval = minInterval
    }

    mutating func revoke() {
        allowed = false
    }

    mutating func shouldSend(at now: Double) -> Bool {
        guard allowed, now.isFinite else { return false }
        if let last = lastSent, now - last < minInterval {
            return false
        }
        lastSent = now
        return true
    }
}
