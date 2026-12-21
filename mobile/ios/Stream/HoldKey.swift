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

// UIKit arbitrates taps and holds on the video separately from the virtual keys.
struct RemoteTouchpad: UIViewRepresentable {
    let update: (HardwareInput) -> Void

    final class Pad: UIView {
        var emit: ((HardwareInput) -> Void)?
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
            accessibilityHint = "Toque para clicar. Toque com dois dedos para o botão direito. Segure e deslize para arrastar."
            accessibilityTraits = [.allowsDirectInteraction]
            for fingers in 1...2 {
                let tap = UITapGestureRecognizer(target:self, action:#selector(click(_:)))
                tap.numberOfTouchesRequired = fingers
                addGestureRecognizer(tap)
            }
            let pan = UIPanGestureRecognizer(target:self, action:#selector(pan(_:)))
            pan.maximumNumberOfTouches = 1
            addGestureRecognizer(pan)
            let hold = UILongPressGestureRecognizer(target:self, action:#selector(hold(_:)))
            hold.minimumPressDuration = 0.4
            addGestureRecognizer(hold)
        }
        private func send(_ input: HardwareInput?) {
            guard let input else { return }
            emit?(input)
            #if DEBUG && targetEnvironment(simulator)
            if ProcessInfo.processInfo.environment["STREAM_TEST_PAD"] == "1" {
                let mark = String(input.clicks) + (input.dx != 0 || input.dy != 0 ? "m" : "")
                if events.last != mark { events.append(mark) }
                accessibilityValue = events.suffix(8).joined(separator:",")
            }
            #endif
        }
        @objc private func click(_ gesture: UITapGestureRecognizer) {
            guard gesture.state == .ended, !stroke.active else { return }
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
    func updateUIView(_ view: Pad, context: Context) { view.emit = update }
    static func dismantleUIView(_ view: Pad, coordinator: ()) { view.emit = nil }
}

struct DirectSurface: UIViewRepresentable {
    let video: CGSize
    let update: (DirectStroke.Point, UInt8) -> Void

    final class SurfaceView: UIView {
        var video = CGSize.zero
        var emit: ((DirectStroke.Point, UInt8) -> Void)?
        private var stroke = DirectStroke()
        private func position(_ touches: Set<UITouch>) -> DirectStroke.Point? {
            guard let p = touches.first?.location(in:self) else { return nil }
            return DirectStroke.map(x:p.x, y:p.y, width:bounds.width, height:bounds.height,
                                    videoWidth:video.width, videoHeight:video.height)
        }
        private func send(_ point: DirectStroke.Point?) {
            guard let point else { return }
            let pressed = stroke.last != nil
            emit?(point, pressed ? 1 : 0)
            #if DEBUG && targetEnvironment(simulator)
            if ProcessInfo.processInfo.environment["STREAM_TEST_PAD"] == "1" {
                let next = pressed ? "1" : "0"
                let prior = accessibilityValue ?? ""
                if !prior.hasSuffix(next) { accessibilityValue = String((prior + next).suffix(8)) }
            }
            #endif
        }
        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
            send(stroke.begin(position(touches)))
        }
        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
            send(stroke.move(position(touches)))
        }
        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
            send(stroke.finish())
        }
        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
            send(stroke.finish())
        }
    }
    func makeUIView(context: Context) -> SurfaceView {
        let view = SurfaceView()
        view.isMultipleTouchEnabled = false
        view.isAccessibilityElement = true
        view.accessibilityLabel = "Vídeo remoto"
        view.accessibilityIdentifier = "session.direct"
        view.accessibilityTraits = [.allowsDirectInteraction]
        return view
    }
    func updateUIView(_ view: SurfaceView, context: Context) {
        view.video = video
        view.emit = update
    }
    static func dismantleUIView(_ view: SurfaceView, coordinator: ()) { view.emit = nil }
}
