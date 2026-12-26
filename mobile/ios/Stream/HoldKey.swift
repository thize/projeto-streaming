import SwiftUI
import UIKit

// Independent controls track separate fingers. UIKit delivers cancellation even
// when a system gesture wins and no touch-up event reaches the SwiftUI view.
struct HoldKey: UIViewRepresentable {
    let name: String
    let held: Bool
    var label: String? = nil
    var identifier: String? = nil
    let update: (Bool) -> Void

    final class Key: UIButton {
        var onState: ((Bool) -> Void)?
        private var down = false
        private var pulse: DispatchWorkItem?
        func press(_ value: Bool) {
            pulse?.cancel()
            pulse = nil
            guard down != value else { return }
            down = value
            onState?(value)
        }
        override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
            press(true)
            return true
        }
        override func continueTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
            press(bounds.contains(touch.location(in:self)))
            return true
        }
        override func endTracking(_ touch: UITouch?, with event: UIEvent?) {
            press(false)
        }
        override func cancelTracking(with event: UIEvent?) {
            press(false)
        }
        override func accessibilityActivate() -> Bool {
            guard !down else { return false }
            press(true)
            let release = DispatchWorkItem { [weak self] in self?.press(false) }
            pulse = release
            DispatchQueue.main.asyncAfter(deadline:.now()+0.12,execute:release)
            return true
        }
    }

    func makeUIView(context: Context) -> Key {
        let view = Key(frame:.zero)
        view.isExclusiveTouch = false
        view.layer.cornerRadius = 9
        view.layer.cornerCurve = .continuous
        view.titleLabel?.font = .preferredFont(forTextStyle:.headline)
        view.titleLabel?.adjustsFontForContentSizeCategory = true
        view.titleLabel?.adjustsFontSizeToFitWidth = true
        view.titleLabel?.minimumScaleFactor = 0.5
        view.setContentCompressionResistancePriority(.defaultLow,for:.horizontal)
        view.setTitleColor(.white,for:.normal)
        return view
    }
    func updateUIView(_ view: Key, context: Context) {
        view.onState = update
        view.setTitle(name,for:.normal)
        view.accessibilityLabel = label ?? (name == "␣" ? "Espaço" : "Tecla " + name)
        view.accessibilityIdentifier = identifier
        view.backgroundColor = held ? .systemBlue : .secondarySystemBackground
    }
    static func dismantleUIView(_ view: Key, coordinator: ()) {
        view.onState = nil
        view.press(false)
    }
}

// Two fingers on the image turn the wheel. After a flick it goes on for a while, until the next touch.
final class WheelGesture: NSObject {
    let pan = UIPanGestureRecognizer()
    var video = CGSize.zero
    var began: ((CGPoint) -> Void)?
    var emit: ((ScrollStroke.Turn) -> Void)?
    private var stroke = ScrollStroke()
    private var link: CADisplayLink?
    private var lastMove = 0.0

    func install(on view: UIView) {
        pan.minimumNumberOfTouches = 2
        pan.maximumNumberOfTouches = 2
        pan.addTarget(self, action:#selector(moved(_:)))
        view.addGestureRecognizer(pan)
    }
    @objc private func moved(_ gesture: UIPanGestureRecognizer) {
        guard let view = gesture.view else { return }
        if gesture.state == .began {
            stop()
            stroke.begin(rate:ScrollStroke.rate(width:view.bounds.width, height:view.bounds.height,
                                                videoWidth:video.width, videoHeight:video.height))
            began?(gesture.location(in:view))
        }
        if [.began,.changed].contains(gesture.state) {
            let delta = gesture.translation(in:view)
            gesture.setTranslation(.zero, in:view)
            lastMove = CACurrentMediaTime()
            if let turn = stroke.move(delta.x,delta.y) { emit?(turn) }
        }
        // Fingers that rest before leaving do not throw, but the system still tells their last speed.
        if gesture.state == .ended, CACurrentMediaTime()-lastMove < 0.08 {
            let speed = gesture.velocity(in:view)
            if stroke.release(speed.x,speed.y) {
                let next = CADisplayLink(target:self, selector:#selector(coast(_:)))
                next.add(to:.main, forMode:.common)
                link = next
            }
        }
    }
    @objc private func coast(_ link: CADisplayLink) {
        guard let turn = stroke.coast(link.targetTimestamp-link.timestamp) else { stop(); return }
        if let turn { emit?(turn) }
    }
    // True when it was still turning: that touch only stops it.
    @discardableResult
    func stop() -> Bool {
        defer { link = nil }
        link?.invalidate()
        return link != nil
    }
}

// UIKit arbitrates taps and holds on the video separately from the virtual keys.
struct RemoteTouchpad: UIViewRepresentable {
    let video: CGSize
    let scroll: (ScrollStroke.Turn) -> Bool
    let update: (HardwareInput) -> Void

    final class Pad: UIView, UIGestureRecognizerDelegate {
        var emit: ((HardwareInput) -> Void)?
        let wheel = WheelGesture()
        private let pointer = UIPanGestureRecognizer()
        private var stopping = false
        private var stroke = TouchpadStroke()
        private var origin = CGPoint.zero
        #if DEBUG && targetEnvironment(simulator)
        private var events: [String] = []
        #endif

        func install() {
            isMultipleTouchEnabled = true
            isAccessibilityElement = true
            accessibilityIdentifier = "session.touchpad"
            accessibilityLabel = "Touchpad remoto"
            accessibilityHint = "Toque para clicar. Toque com dois dedos para o botão direito. Deslize com dois dedos para rolar. Segure e deslize para arrastar."
            accessibilityTraits = [.allowsDirectInteraction]
            for fingers in 1...2 {
                let tap = UITapGestureRecognizer(target:self, action:#selector(click(_:)))
                tap.numberOfTouchesRequired = fingers
                addGestureRecognizer(tap)
            }
            pointer.addTarget(self, action:#selector(pan(_:)))
            pointer.maximumNumberOfTouches = 1
            pointer.delegate = self
            addGestureRecognizer(pointer)
            wheel.install(on:self)
            // The second finger may land when the first one is already moving the pointer.
            wheel.began = { [weak self] _ in
                guard let self else { return }
                self.send(self.stroke.finish())
            }
            let hold = UILongPressGestureRecognizer(target:self, action:#selector(hold(_:)))
            hold.minimumPressDuration = 0.4
            addGestureRecognizer(hold)
        }
        func gestureRecognizer(_ gesture: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            gesture === pointer && other === wheel.pan
        }
        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
            // Only the first finger tells: the second one of a tap finds the wheel already still.
            let turning = wheel.stop()
            if event?.touches(for:self)?.count == touches.count { stopping = turning }
            super.touchesBegan(touches, with:event)
        }
        private func send(_ input: HardwareInput?) {
            guard let input else { return }
            emit?(input)
            record(String(input.clicks) + (input.dx != 0 || input.dy != 0 ? "m" : ""))
        }
        func record(_ mark: String) {
            #if DEBUG && targetEnvironment(simulator)
            if ProcessInfo.processInfo.environment["STREAM_TEST_PAD"] == "1" {
                if events.last != mark { events.append(mark) }
                accessibilityValue = events.suffix(8).joined(separator:",")
            }
            #endif
        }
        @objc private func click(_ gesture: UITapGestureRecognizer) {
            guard gesture.state == .ended, !stroke.active, !stopping else { return }
            send(HardwareInput(clicks: gesture.numberOfTouchesRequired == 2 ? 2 : 1))
            send(HardwareInput())
        }
        @objc private func pan(_ gesture: UIPanGestureRecognizer) {
            if gesture.state == .began { stroke.begin(drag:false) }
            guard !stroke.dragging else { return }
            let delta = gesture.translation(in:self)
            if [.began,.changed,.ended].contains(gesture.state) {
                send(stroke.move(delta.x,delta.y))
            }
            if [.ended,.cancelled,.failed].contains(gesture.state) { send(stroke.finish()) }
        }
        @objc private func hold(_ gesture: UILongPressGestureRecognizer) {
            let point = gesture.location(in:self)
            switch gesture.state {
            case .began:
                origin = point
                stroke.begin(drag:true)
                send(stroke.move(0,0))
            case .changed:
                if stroke.dragging { send(stroke.move(point.x-origin.x,point.y-origin.y)) }
            case .ended,.cancelled,.failed:
                if stroke.dragging { send(stroke.finish()) }
            default: break
            }
        }
    }
    func makeUIView(context: Context) -> Pad {
        let view = Pad()
        view.install()
        return view
    }
    func updateUIView(_ view: Pad, context: Context) {
        view.emit = update
        view.wheel.video = video
        view.wheel.emit = { [weak view] turn in
            if scroll(turn) { view?.record(turn.mark) }
        }
    }
    static func dismantleUIView(_ view: Pad, coordinator: ()) {
        view.wheel.stop()
        view.wheel.emit = nil
        view.emit = nil
    }
}

extension ScrollStroke.Turn {
    // For the interface tests: the direction, and not how far it went.
    var mark: String { vertical > 0 ? "u" : vertical < 0 ? "d" : horizontal > 0 ? "r" : "l" }
}

struct DirectSurface: UIViewRepresentable {
    let video: CGSize
    let scroll: (ScrollStroke.Turn) -> Bool
    let update: (DirectStroke.Point, UInt8) -> Void

    final class SurfaceView: UIView {
        // One finger presses where it is. Two never land together, so the button waits a moment
        // for the second one: otherwise every scroll would begin with a click.
        private enum Contact { case none, waiting(CGPoint), pressed, several }
        private static let patience = 0.07
        var video = CGSize.zero { didSet { wheel.video = video } }
        var emit: ((DirectStroke.Point, UInt8) -> Void)?
        let wheel = WheelGesture()
        private var stroke = DirectStroke()
        private var contact = Contact.none
        private var press: DispatchWorkItem?
        private var stopping = false

        func install() {
            isMultipleTouchEnabled = true
            wheel.install(on:self)
            wheel.began = { [weak self] point in
                guard let self, let point = self.position(point) else { return }
                self.report(point, 0)
            }
            let tap = UITapGestureRecognizer(target:self, action:#selector(secondary(_:)))
            tap.numberOfTouchesRequired = 2
            addGestureRecognizer(tap)
        }
        private func position(_ p: CGPoint) -> DirectStroke.Point? {
            DirectStroke.map(x:p.x, y:p.y, width:bounds.width, height:bounds.height,
                             videoWidth:video.width, videoHeight:video.height)
        }
        private func position(_ touches: Set<UITouch>) -> DirectStroke.Point? {
            touches.first.flatMap { position($0.location(in:self)) }
        }
        private func send(_ point: DirectStroke.Point?) {
            guard let point else { return }
            report(point, stroke.last != nil ? 1 : 0)
        }
        private func report(_ point: DirectStroke.Point, _ buttons: UInt8) {
            emit?(point, buttons)
            record(String(buttons))
        }
        func record(_ mark: String) {
            #if DEBUG && targetEnvironment(simulator)
            if ProcessInfo.processInfo.environment["STREAM_TEST_PAD"] == "1" {
                let prior = accessibilityValue ?? ""
                if !prior.hasSuffix(mark) { accessibilityValue = String((prior + mark).suffix(8)) }
            }
            #endif
        }
        @objc private func secondary(_ gesture: UITapGestureRecognizer) {
            guard gesture.state == .ended, !stopping, let point = position(gesture.location(in:self)) else { return }
            report(point, 2)
            report(point, 0)
        }
        private func pressNow() {
            guard case .waiting(let start) = contact else { return }
            press?.cancel()
            contact = .pressed
            send(stroke.begin(position(start)))
        }
        func cancel() {
            press?.cancel()
            press = nil
            contact = .none
            send(stroke.finish())
            wheel.stop()
        }
        private func lifted(_ event: UIEvent?) {
            let left = event?.touches(for:self)?.contains { $0.phase != .ended && $0.phase != .cancelled } ?? false
            if !left { contact = .none }
        }
        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
            let turning = wheel.stop()
            if case .none = contact { stopping = turning }
            guard case .none = contact, touches.count == 1, !turning, let touch = touches.first else {
                press?.cancel()
                if case .pressed = contact { send(stroke.finish()) }
                contact = .several
                return
            }
            contact = .waiting(touch.location(in:self))
            let work = DispatchWorkItem { [weak self] in self?.pressNow() }
            press = work
            DispatchQueue.main.asyncAfter(deadline:.now()+Self.patience, execute:work)
        }
        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
            if case .waiting(let start) = contact, let now = touches.first?.location(in:self),
               hypot(now.x-start.x, now.y-start.y) > 8 { pressNow() }
            if case .pressed = contact { send(stroke.move(position(touches))) }
        }
        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
            pressNow()
            if case .pressed = contact { send(stroke.finish()) }
            lifted(event)
        }
        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
            press?.cancel()
            if case .waiting = contact { contact = .several }
            if case .pressed = contact { send(stroke.finish()) }
            lifted(event)
        }
    }
    func makeUIView(context: Context) -> SurfaceView {
        let view = SurfaceView()
        view.install()
        view.isAccessibilityElement = true
        view.accessibilityLabel = "Vídeo remoto"
        view.accessibilityIdentifier = "session.direct"
        view.accessibilityHint = "Toque para clicar. Toque com dois dedos para o botão direito. Deslize com dois dedos para rolar."
        view.accessibilityTraits = [.allowsDirectInteraction]
        return view
    }
    func updateUIView(_ view: SurfaceView, context: Context) {
        view.video = video
        view.emit = update
        view.wheel.emit = { [weak view] turn in
            if scroll(turn) { view?.record(turn.mark) }
        }
    }
    static func dismantleUIView(_ view: SurfaceView, coordinator: ()) {
        view.emit = nil
        view.wheel.emit = nil
        view.cancel()
    }
}
