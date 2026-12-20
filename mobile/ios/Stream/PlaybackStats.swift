import Foundation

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
    private(set) var submitted = 0
    private(set) var completed = 0
    private(set) var errors = 0
    private(set) var frames = 0
    private(set) var retryLast = false
    var hasCapacity: Bool { pending.count < 2 }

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
