// Snapshots are repeated while a key is held. After focus loss, an old
// press stays blocked until a snapshot confirms its release.
struct GameInputGate {
    // Same value as POINTER_TIMEOUT in desktop/src/apple.rs.
    static let pointerTimeout = 0.250
    private var current = 0
    private var blocked = 0
    private var last: Double?

    enum Access { case active, background, revoked }
    private var revoked = false

    // Focus can return. Loss of authorization, display or process ends this
    // control lease, including a loss seen between two watchdog ticks.
    mutating func access(trusted: Bool, display: Bool, running: Bool, focused: Bool) -> Access {
        if !trusted || !display || !running { revoked = true }
        if revoked || !focused { suspend() }
        return revoked ? .revoked : (focused ? .active : .background)
    }

    mutating func suspend() {
        blocked = current
        last = nil
    }

    mutating func needsRelease(active: Bool, now: Double) -> Bool {
        guard !revoked, active, last.map({ now - $0 <= Self.pointerTimeout }) ?? true else {
            suspend()
            return true
        }
        return false
    }

    mutating func receive(keys: Int, buttons: Int, active: Bool, now: Double) -> (keys: Int, buttons: Int)? {
        // Check elapsed time here too, in case input arrives before a delayed timer.
        _ = needsRelease(active: active, now: now)
        current = (keys & 127) | ((buttons & 31) << 7)
        guard !revoked, active else { suspend(); return nil }
        last = now
        blocked &= current
        let output = current & ~blocked
        return (output & 127, output >> 7)
    }
}

// macOS apps read double and triple clicks from the event, not from its timing.
struct ClickCounter {
    static let maxDistance = 5.0
    private var last: (button: Int, time: Double, x: Double, y: Double)?
    private var counts = [Int](repeating: 1, count: 5)

    mutating func press(button: Int, x: Double, y: Double, now: Double, interval: Double) {
        var count = 1
        if let last, last.button == button, now - last.time <= interval,
           abs(x - last.x) <= Self.maxDistance, abs(y - last.y) <= Self.maxDistance {
            count = min(counts[button] + 1, 3)
        }
        counts[button] = count
        last = (button, now, x, y)
    }

    // Drags and the release repeat the count of their press.
    func count(button: Int) -> Int { counts[button] }
}

// Keeps what the division drops, so slow scrolling is not lost.
struct ScrollRemainder {
    private var rest = 0

    mutating func take(_ delta: Int) -> Int {
        if delta != 0 && rest != 0 && (delta < 0) != (rest < 0) { rest = 0 }
        let total = rest + delta
        rest = total % 4
        return total / 4
    }
}
