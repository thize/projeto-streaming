import Foundation

struct PlaybackOverlayMetrics: Equatable {
    let rxFPS: Double
    let renderFPS: Double
    let decodeAvgMs: Double
    let decoded: Int
    let rendered: Int
    let superseded: Int
    let gpuErrors: Int
}

/// Access under Player's lock. A viewport change may redraw the same decoded image.
/// A GPU completion is observable here, physical scan-out is not.
struct PlaybackStats {
    private struct Command {
        let frame: UInt64
        var counted: Bool
    }

    private var pending: [Int: Command] = [:]
    private var newestSuccess: UInt64?
    private var first: TimeInterval?
    private var last: TimeInterval?
    private var rxWindowStart: TimeInterval?
    private var rxWindowCount = 0
    private var recentRxFPS: Double = 0
    private var renderWindowStart: TimeInterval?
    private var renderWindowCount = 0
    private var recentRenderFPS: Double = 0
    private(set) var submitted = 0
    private(set) var completed = 0
    private(set) var errors = 0
    private(set) var frames = 0
    private(set) var decoded = 0
    private(set) var superseded = 0
    private(set) var decodeAvgMs: Double = 0
    private(set) var retryLast = false
    var hasCapacity: Bool { pending.count < 2 }

    mutating func recordDecoded(at now: TimeInterval, decodeMs: Double, supersededPrevious: Bool) {
        decoded += 1
        if supersededPrevious { superseded += 1 }
        if decodeMs.isFinite && decodeMs >= 0 {
            decodeAvgMs = decoded == 1 ? decodeMs : (decodeAvgMs * 0.8 + decodeMs * 0.2)
        }
        guard now.isFinite else { return }
        if let start = rxWindowStart {
            rxWindowCount += 1
            let dt = now - start
            if dt >= 1.0 {
                recentRxFPS = Double(rxWindowCount) / dt
                rxWindowStart = now
                rxWindowCount = 0
            }
        } else {
            rxWindowStart = now
            rxWindowCount = 0
        }
    }

    mutating func begin(_ frame: UInt64) -> Int? {
        guard hasCapacity else { return nil }
        submitted += 1
        retryLast = false
        pending[submitted] = Command(frame: frame, counted: newestSuccess == frame)
        return submitted
    }

    mutating func finish(_ ticket: Int, success: Bool, now: TimeInterval) {
        guard let command = pending.removeValue(forKey: ticket) else { return }
        guard success else {
            errors += 1
            if ticket == submitted { retryLast = true }
            return
        }
        completed += 1
        guard !command.counted else { return }
        // Callbacks can arrive out of order, including two sizes of one frame.
        for (key, other) in pending where other.frame == command.frame {
            pending[key]?.counted = true
        }
        newestSuccess = max(newestSuccess ?? 0, command.frame)
        frames += 1
        if first == nil { first = now }
        last = now
        if now.isFinite {
            if let start = renderWindowStart {
                renderWindowCount += 1
                let dt = now - start
                if dt >= 1.0 {
                    recentRenderFPS = Double(renderWindowCount) / dt
                    renderWindowStart = now
                    renderWindowCount = 0
                }
            } else {
                renderWindowStart = now
                renderWindowCount = 0
            }
        }
    }

    func overlay(at now: TimeInterval) -> PlaybackOverlayMetrics {
        let cumulativeRender: Double
        if let first, now - first >= 0.5, frames > 1 {
            cumulativeRender = Double(frames - 1) / (now - first)
        } else {
            cumulativeRender = 0
        }
        let renderRate: Double
        if let last, now - last >= 2.0 {
            renderRate = 0
        } else if recentRenderFPS > 0 {
            renderRate = recentRenderFPS
        } else {
            renderRate = cumulativeRender
        }
        let rxRate: Double
        if let start = rxWindowStart, now - start >= 2.0, rxWindowCount == 0 {
            rxRate = 0
        } else if recentRxFPS > 0 {
            rxRate = recentRxFPS
        } else if let start = rxWindowStart, now - start >= 0.5, rxWindowCount > 0 {
            rxRate = Double(rxWindowCount) / (now - start)
        } else {
            rxRate = renderRate
        }
        return PlaybackOverlayMetrics(
            rxFPS: rxRate,
            renderFPS: renderRate,
            decodeAvgMs: decodeAvgMs,
            decoded: decoded,
            rendered: frames,
            superseded: superseded,
            gpuErrors: errors
        )
    }

    func summary(at now: TimeInterval) -> String {
        let failures = errors == 0 ? "" : " · Falhas no Metal: \(errors)"
        guard let first, let last else { return "Aguardando vídeo" + failures }
        let elapsed = max(0, now - first)
        guard elapsed >= 1 else { return "Medindo vídeo…" + failures }
        let age = max(0, Int(now - last))
        let stall = age >= 2 ? " · Sem quadro novo há \(age) s" : ""
        return String(format:"Metal %.1f fps · %02d:%02d:%02d", Double(frames-1)/elapsed,
                      Int(elapsed)/3600, Int(elapsed)/60%60, Int(elapsed)%60) + stall + failures
    }
}

// One keyframe request for a run of decode failures, and another if the keyframe fails too.
struct DecodeFailure {
    private var asked = false
    mutating func failed(keyframe: Bool) -> Bool {
        if asked && !keyframe { return false }
        asked = true
        return true
    }
    mutating func decoded() { asked = false }
}

// Access units waiting for the decoder. A backlog is dropped up to the next keyframe:
// skipping a single frame would break the ones that refer to it.
struct DecodeBacklog {
    // Half a second at 60 fps, so the burst after a lost packet still fits.
    static let limit = 30
    private var waiting = 0
    private var skipping = false
    private var ask = false
    private var lostKeyframe = false
    private(set) var closed = false

    mutating func admit(keyframe: @autoclosure () -> Bool) -> Bool {
        if closed { return false }
        if waiting >= Self.limit {
            if !skipping { ask = true }
            else if keyframe() { lostKeyframe = true }
            skipping = true
        } else if skipping {
            if keyframe() {
                skipping = false
                lostKeyframe = false
            } else if lostKeyframe {
                // The one asked for came while there was no room.
                lostKeyframe = false
                ask = true
            }
        }
        if skipping { return false }
        waiting += 1
        return true
    }
    // True once when the computer has to be asked for a keyframe.
    mutating func takeRequest() -> Bool {
        defer { ask = false }
        return ask
    }
    mutating func done() { waiting -= 1 }
    mutating func close() { closed = true }

    // An H.264 IDR slice, or the HEVC VPS that precedes each of its keyframes. HEVC NAL
    // headers are even here, so they never look like the former.
    static func isKeyframe(_ bytes: Data) -> Bool {
        var zeros = 0, header = false
        var previous: UInt8 = 0
        for byte in bytes {
            if header {
                if byte & 0x9f == 5 { return true }
                previous = byte
                header = false
                zeros = 0
                continue
            }
            if previous == 0x40 && byte == 1 { return true }
            previous = 0
            if byte == 0 { zeros += 1; continue }
            header = byte == 1 && zeros >= 2
            zeros = 0
        }
        return false
    }
}
