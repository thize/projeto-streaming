// Snapshots are repeated while a key is held. After focus loss, an old
// press stays blocked until a snapshot confirms its release.
struct GameInputGate {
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
        guard !revoked, active, last.map({ now - $0 <= 0.120 }) ?? true else {
            suspend()
            return true
        }
        return false
    }

    mutating func receive(keys: Int, buttons: Int, active: Bool, now: Double) -> (keys: Int, buttons: Int)? {
        // Check elapsed time here too, in case input arrives before a delayed timer.
        _ = needsRelease(active: active, now: now)
        current = (keys & 127) | ((buttons & 3) << 7)
        guard !revoked, active else { suspend(); return nil }
        last = now
        blocked &= current
        let output = current & ~blocked
        return (output & 127, output >> 7)
    }
}
