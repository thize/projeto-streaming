import Foundation

// The remote protocol carries a seven-key mask, two mouse buttons and a pointer.
// A key held across a focus change must return to neutral before it is sent again.
struct HardwareInput: Equatable {
    var keys: UInt8 = 0
    var clicks: UInt8 = 0
    var dx: Int32 = 0
    var dy: Int32 = 0

    mutating func directions(horizontal: Float, vertical: Float) {
        if vertical > 0.3 { keys |= 1 }
        if horizontal < -0.3 { keys |= 2 }
        if vertical < -0.3 { keys |= 4 }
        if horizontal > 0.3 { keys |= 8 }
    }
    static func delta(_ axis: Float) -> Int32 {
        guard axis.isFinite, abs(axis) > 0.15 else { return 0 }
        return Int32(min(1,max(-1,axis))*22)
    }
}

struct InputLatch: Equatable {
    private var heldKeys: UInt8 = 0
    private var heldClicks: UInt8 = 0
    private var heldStick = false

    mutating func reset() {
        heldKeys = 127
        heldClicks = 3
        heldStick = true
    }

    mutating func filter(_ sample: HardwareInput) -> HardwareInput {
        heldKeys &= sample.keys
        heldClicks &= sample.clicks
        if sample.dx == 0 && sample.dy == 0 { heldStick = false }
        return HardwareInput(keys:sample.keys & ~heldKeys, clicks:sample.clicks & ~heldClicks,
                             dx:heldStick ? 0 : sample.dx, dy:heldStick ? 0 : sample.dy)
    }
}

// Keep the active device stable if enumeration order changes. A newly selected
// device may already have keys held, including when replacing a disconnected pad.
struct DeviceInput<Device: AnyObject>: Equatable {
    private(set) var device: Device?
    private var latch = InputLatch()

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.device === rhs.device && lhs.latch == rhs.latch
    }

    mutating func reset() { latch.reset() }

    mutating func sample(_ available: [Device], read: (Device) -> HardwareInput) -> HardwareInput {
        if device == nil || !available.contains(where: { $0 === device }) {
            device = available.first
            latch.reset()
        }
        guard let device else { return HardwareInput() }
        return latch.filter(read(device))
    }
}

extension HardwareInput {
    func combiningKeys(_ keyboard: HardwareInput) -> HardwareInput {
        var result = self
        result.keys |= keyboard.keys
        return result
    }
}

// Track cumulative translation from UIKit so fractional motion isn't lost.
struct TouchpadStroke {
    private(set) var active = false
    private(set) var dragging = false
    private var x: Int32 = 0
    private var y: Int32 = 0

    mutating func begin(drag: Bool) {
        self = TouchpadStroke()
        active = true
        dragging = drag
    }

    mutating func move(_ horizontal: Double, _ vertical: Double) -> HardwareInput? {
        guard active, horizontal.isFinite, vertical.isFinite,
              abs(horizontal) <= 1_000_000, abs(vertical) <= 1_000_000 else { return nil }
        let nextX = Int32(horizontal * 2), nextY = Int32(vertical * 2)
        defer { x = nextX; y = nextY }
        return HardwareInput(clicks: dragging ? 1 : 0, dx: nextX - x, dy: nextY - y)
    }

    mutating func finish() -> HardwareInput? {
        guard active else { return nil }
        self = TouchpadStroke()
        return HardwareInput()
    }
}

// Two fingers turn the wheel of the computer. 120 units are a notch, up and right are positive.
struct ScrollStroke {
    struct Turn: Equatable {
        var vertical: Int16 = 0
        var horizontal: Int16 = 0
    }
    private enum Axis { case undecided, vertical, horizontal, both }
    private var axis = Axis.undecided
    private var rate = 2.4
    private var travel = (x: 0.0, y: 0.0)
    private var owed = (x: 0.0, y: 0.0)
    private var speed = (x: 0.0, y: 0.0)

    // Wheel units for each point, so that the content moves what the fingers moved.
    // Browsers and current programs move 100 pixels for a notch, as in macos/Scroll.h.
    static func rate(width: Double, height: Double, videoWidth: Double, videoHeight: Double) -> Double {
        guard [width,height,videoWidth,videoHeight].allSatisfy({ $0.isFinite && $0 > 0 }) else { return 2.4 }
        return min(8, max(1, 1.2 / min(width/videoWidth, height/videoHeight)))
    }

    mutating func begin(rate: Double) {
        self = ScrollStroke()
        self.rate = rate
    }

    mutating func move(_ dx: Double, _ dy: Double) -> Turn? {
        guard dx.isFinite, dy.isFinite, abs(dx) <= 100_000, abs(dy) <= 100_000 else { return nil }
        travel.x += dx
        travel.y += dy
        if axis == .undecided {
            // A page does not slide sideways because the fingers were not quite straight.
            let across = abs(travel.x), along = abs(travel.y)
            guard max(across,along) >= 4 else { return nil }
            axis = along > across*1.5 ? .vertical : across > along*1.5 ? .horizontal : .both
            return turn(travel.x,travel.y)
        }
        return turn(dx,dy)
    }

    private mutating func turn(_ dx: Double, _ dy: Double) -> Turn? {
        if axis != .vertical { owed.x -= dx*rate }
        if axis != .horizontal { owed.y += dy*rate }
        func take(_ value: inout Double) -> Int16 {
            let whole = min(2400, max(-2400, value.rounded(.towardZero)))
            value -= whole
            return Int16(whole)
        }
        let next = Turn(vertical:take(&owed.y), horizontal:take(&owed.x))
        return next == Turn() ? nil : next
    }

    // Points per second when the fingers left. False when it was a stop and not a flick.
    mutating func release(_ x: Double, _ y: Double) -> Bool {
        guard x.isFinite, y.isFinite, axis != .undecided else { return false }
        speed.x = axis == .vertical ? 0 : min(6000, max(-6000, x))
        speed.y = axis == .horizontal ? 0 : min(6000, max(-6000, y))
        return hypot(speed.x,speed.y) >= 150
    }

    // The deceleration of the lists of the system. Nil once it has stopped.
    mutating func coast(_ seconds: Double) -> Turn?? {
        guard seconds.isFinite, seconds >= 0, hypot(speed.x,speed.y) >= 20 else { return .none }
        let decay = log(0.998)*1000
        let left = exp(decay*min(seconds,0.1))
        let share = (left-1)/decay
        let step = (x: speed.x*share, y: speed.y*share)
        speed.x *= left
        speed.y *= left
        return .some(turn(step.x,step.y))
    }
}

// Only a new finger inside the rendered image may press the remote button.
// Leaving the image releases at the last valid point until the next touch.
struct DirectStroke {
    struct Point: Equatable {
        let x: Int32
        let y: Int32
    }
    private(set) var last: Point?

    static func map(x: Double, y: Double, width: Double, height: Double,
                    videoWidth: Double, videoHeight: Double) -> Point? {
        guard [width,height,videoWidth,videoHeight].allSatisfy({ $0.isFinite && $0 > 0 }) else { return nil }
        let scale = min(width/videoWidth, height/videoHeight)
        let w = videoWidth*scale, h = videoHeight*scale
        let u = (x-(width-w)/2)/w, v = (y-(height-h)/2)/h
        guard (0...1).contains(u), (0...1).contains(v) else { return nil }
        return Point(x:Int32(u*65535), y:Int32(v*65535))
    }

    mutating func begin(_ point: Point?) -> Point? {
        last = point
        return last
    }
    mutating func move(_ point: Point?) -> Point? {
        guard let previous = last else { return nil }
        last = point
        return point ?? previous
    }
    mutating func finish() -> Point? { move(nil) }
}
