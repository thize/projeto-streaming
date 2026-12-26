// Siri Remote and panel logic. Foundation only, so it runs in tests outside Apple platforms.
import Foundation

enum RemoteAction: Equatable {
    case pointer(dx: Int32, dy: Int32, buttons: UInt8)
    case scroll(vertical: Int16, horizontal: Int16) // 120 is one wheel notch, up and right are positive
}

// The computer's pointer moves further for a fast swipe than for a slow one.
enum PointerCurve {
    static let pixelsPerUnit = 420.0 // the touch surface spans -1...1 on each axis
    static let slow = 0.7, fast = 3.0 // gains
    static let slowSpeed = 0.6, fastSpeed = 6.0 // units per second

    static func gain(speed: Double) -> Double {
        guard speed.isFinite else { return slow }
        let t = max(0, min(1, (speed - slowSpeed) / (fastSpeed - slowSpeed)))
        return slow + (fast - slow) * t
    }
}

// Turns the Siri Remote into a mouse: swipe moves, click is the left button, a long click the
// right one, and pressing then sliding drags.
struct RemoteControl {
    static let longPress = 0.5
    static let dragDistance = 0.15
    static let scrollStep = 1.0 / 32 // pad travel for a quarter of a notch
    static let wheelStep = 30.0
    static let left: UInt8 = 1, right: UInt8 = 2

    private enum Click: Equatable {
        case idle
        case pressed(since: Double, travel: Double)
        case dragging
        case spent
    }
    private var click = Click.idle
    private var last: (x: Double, y: Double, time: Double)?
    private var restX = 0.0, restY = 0.0
    private var scrollX = 0.0, scrollY = 0.0
    var scrolling = false {
        didSet { scrollX = 0; scrollY = 0 }
    }

    var held: UInt8 { click == .dragging ? Self.left : 0 }

    // Absolute pad position with +y up. Exactly (0, 0) is how a lifted finger is reported.
    mutating func touch(x: Double, y: Double, at time: Double) -> [RemoteAction] {
        guard x.isFinite, y.isFinite, time.isFinite, x != 0 || y != 0 else {
            last = nil
            return []
        }
        let previous = last
        last = (x, y, time)
        guard let previous else { return [] }
        let dx = x - previous.x, dy = previous.y - y // screen coordinates grow downwards
        let distance = (dx * dx + dy * dy).squareRoot()
        var actions: [RemoteAction] = []
        if case .pressed(let since, let travel) = click {
            // A finger rolls while it clicks: nothing moves until it clearly slides.
            let total = travel + distance
            if total < Self.dragDistance {
                click = .pressed(since: since, travel: total)
                return []
            }
            click = .dragging
            actions.append(.pointer(dx: 0, dy: 0, buttons: Self.left))
        }
        if scrolling && click != .dragging { return actions + scroll(dx, dy) }
        let speed = distance / max(1.0 / 240, time - previous.time)
        let gain = PointerCurve.gain(speed: speed) * PointerCurve.pixelsPerUnit
        restX += dx * gain
        restY += dy * gain
        let px = restX.rounded(.towardZero), py = restY.rounded(.towardZero)
        restX -= px
        restY -= py
        if px != 0 || py != 0 {
            actions.append(.pointer(dx: Int32(px), dy: Int32(py), buttons: held))
        }
        return actions
    }

    // The swipe turns the wheel along its main axis; what is left over waits for the next sample.
    private mutating func scroll(_ dx: Double, _ dy: Double) -> [RemoteAction] {
        scrollX += dx
        scrollY += dy
        let vertical = abs(scrollY) >= abs(scrollX)
        let travel = vertical ? scrollY : scrollX
        let steps = (travel / Self.scrollStep).rounded(.towardZero)
        guard steps != 0 else { return [] }
        let rest = travel - steps * Self.scrollStep
        scrollX = vertical ? 0 : rest
        scrollY = vertical ? rest : 0
        let wheel = Int16(max(-2400, min(2400, steps * Self.wheelStep)))
        return [vertical ? .scroll(vertical: -wheel, horizontal: 0) : .scroll(vertical: 0, horizontal: wheel)]
    }

    mutating func press(_ down: Bool, at time: Double) -> [RemoteAction] {
        if down {
            if click == .idle { click = .pressed(since: time, travel: 0) }
            return []
        }
        let previous = click
        click = .idle
        switch previous {
        case .pressed(let since, _):
            return tap(time - since >= Self.longPress ? Self.right : Self.left)
        case .dragging:
            return [.pointer(dx: 0, dy: 0, buttons: 0)]
        case .idle, .spent:
            return []
        }
    }

    // Call often: the right button fires while the click is still held.
    mutating func tick(at time: Double) -> [RemoteAction] {
        guard case .pressed(let since, _) = click, time - since >= Self.longPress else { return [] }
        click = .spent
        return tap(Self.right)
    }

    private func tap(_ button: UInt8) -> [RemoteAction] {
        [.pointer(dx: 0, dy: 0, buttons: button), .pointer(dx: 0, dy: 0, buttons: 0)]
    }

    // Forget everything held. The session releases the buttons on the computer itself.
    mutating func reset() {
        click = .idle
        last = nil
        restX = 0; restY = 0; scrollX = 0; scrollY = 0
    }
}

// Menu and Play/Pause act on release, and only for a press that started while they were ours.
// The press that closed the panel cannot open it again.
struct ButtonTap {
    private var armed = false

    mutating func changed(pressed: Bool, enabled: Bool) -> Bool {
        if pressed {
            armed = enabled
            return false
        }
        defer { armed = false }
        return armed && enabled
    }
}

// Menu+Options held on a game controller, once per hold.
struct ChordHold {
    static let seconds = 1.0
    private var since: Double?
    private var fired = false

    mutating func update(pressed: Bool, at time: Double) -> Bool {
        guard pressed else {
            since = nil
            fired = false
            return false
        }
        guard let since else {
            self.since = time
            return false
        }
        if fired || time - since < Self.seconds { return false }
        fired = true
        return true
    }
}

enum PanelPage: Equatable { case main, quality, info }

struct PanelState: Equatable {
    private(set) var page: PanelPage?
    var isOpen: Bool { page != nil }

    // True when the panel just opened, so everything held has to be released.
    mutating func open() -> Bool {
        guard page == nil else { return false }
        page = .main
        return true
    }
    mutating func show(_ next: PanelPage) {
        if page != nil { page = next }
    }
    // Menu goes back one level. True when the panel just closed.
    mutating func back() -> Bool {
        switch page {
        case nil: return false
        case .main?: return close()
        default:
            page = .main
            return false
        }
    }
    mutating func close() -> Bool {
        guard page != nil else { return false }
        page = nil
        return true
    }
}
