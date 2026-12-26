import Foundation

var failures = 0
func check(_ condition: Bool, _ name: String) {
    if !condition {
        failures += 1
        print("FAIL: \(name)")
    }
}
func pointer(_ actions: [RemoteAction]) -> (dx: Int, dy: Int, buttons: [UInt8]) {
    var total = (dx: 0, dy: 0, buttons: [UInt8]())
    for case let .pointer(dx, dy, buttons) in actions {
        total.dx += Int(dx)
        total.dy += Int(dy)
        total.buttons.append(buttons)
    }
    return total
}

@main
struct RemotePointerTest {
    static func main() {
        check(PointerCurve.gain(speed: 0) == PointerCurve.slow, "slow gain")
        check(PointerCurve.gain(speed: 100) == PointerCurve.fast, "fast gain is bounded")
        check(PointerCurve.gain(speed: .nan) == PointerCurve.slow, "invalid speed")
        check(PointerCurve.gain(speed: 2) < PointerCurve.gain(speed: 4), "gain grows with speed")

        var remote = RemoteControl()
        check(remote.touch(x: 0.2, y: 0.2, at: 0).isEmpty, "first contact only sets the origin")
        let slow = pointer(remote.touch(x: 0.3, y: 0.3, at: 1))
        check(slow.dx > 0 && slow.dy < 0 && slow.buttons == [0], "up on the pad is up on screen")
        check(remote.touch(x: 0, y: 0, at: 1.1).isEmpty, "lift does not jump back")
        check(remote.touch(x: -0.8, y: 0.5, at: 2).isEmpty, "a new contact does not jump")
        let quick = pointer(remote.touch(x: -0.7, y: 0.5, at: 2.01))
        check(quick.dx > slow.dx * 2, "a fast swipe goes further")
        check(remote.touch(x: .nan, y: 0, at: 3).isEmpty, "invalid sample")

        // Fractions add up instead of being lost.
        remote = RemoteControl()
        _ = remote.touch(x: 0.1, y: 0.1, at: 0)
        var crawled = 0
        for i in 1...100 { crawled += pointer(remote.touch(x: 0.1 + Double(i) * 0.001, y: 0.1, at: Double(i))).dx }
        check(abs(crawled - Int(0.1 * PointerCurve.pixelsPerUnit * PointerCurve.slow)) <= 1, "fractions accumulate")

        remote = RemoteControl()
        check(remote.press(true, at: 0).isEmpty, "press waits")
        check(pointer(remote.press(false, at: 0.2)).buttons == [1, 0], "click is the left button")
        _ = remote.press(true, at: 1)
        check(remote.tick(at: 1.2).isEmpty, "not long yet")
        check(pointer(remote.tick(at: 1.6)).buttons == [2, 0], "long click is the right button")
        check(remote.tick(at: 1.7).isEmpty && remote.press(false, at: 1.8).isEmpty, "long click fires once")
        _ = remote.press(true, at: 2)
        check(pointer(remote.press(false, at: 2.9)).buttons == [2, 0], "long click without a tick")
        check(remote.press(false, at: 3).isEmpty, "release without press")

        // A rolling finger does not move while clicking; a slide drags.
        remote = RemoteControl()
        _ = remote.touch(x: 0.2, y: 0.2, at: 0)
        _ = remote.press(true, at: 0)
        check(remote.touch(x: 0.25, y: 0.2, at: 0.05).isEmpty, "jitter is ignored")
        let drag = pointer(remote.touch(x: 0.5, y: 0.2, at: 0.1))
        check(drag.buttons == [1, 1] && drag.dx > 0, "sliding while pressed drags")
        check(remote.held == 1, "a drag keeps the button for whoever sends keys meanwhile")
        check(remote.tick(at: 2).isEmpty, "a drag is not a right click")
        check(pointer(remote.press(false, at: 2.1)).buttons == [0] && remote.held == 0, "drag releases")

        remote = RemoteControl()
        _ = remote.press(true, at: 0)
        remote.reset()
        check(remote.press(false, at: 0.1).isEmpty && remote.tick(at: 2).isEmpty, "reset forgets the press")

        remote = RemoteControl()
        remote.scrolling = true
        _ = remote.touch(x: 0.1, y: 0.8, at: 0)
        check(remote.touch(x: 0.1, y: 0.29, at: 0.1) == [.scroll(vertical: -480, horizontal: 0)], "swipe down scrolls down")
        check(remote.touch(x: 0.36, y: 0.29, at: 0.2) == [.scroll(vertical: 0, horizontal: 240)], "sideways scroll")
        check(remote.touch(x: 0.36, y: 0.3, at: 0.3).isEmpty, "small movement waits")
        check(remote.touch(x: 0.36, y: 0.33, at: 0.4) == [.scroll(vertical: 30, horizontal: 0)], "small movements add up")

        var tap = ButtonTap()
        check(!tap.changed(pressed: true, enabled: true) && tap.changed(pressed: false, enabled: true), "tap on release")
        check(!tap.changed(pressed: false, enabled: true), "no tap without press")
        _ = tap.changed(pressed: true, enabled: false)
        check(!tap.changed(pressed: false, enabled: true), "the press that closed the panel does not reopen it")

        var chord = ChordHold()
        check(!chord.update(pressed: true, at: 0), "chord starts")
        check(!chord.update(pressed: true, at: 0.9), "chord too short")
        check(chord.update(pressed: true, at: 1.0), "chord after one second")
        check(!chord.update(pressed: true, at: 3), "chord fires once")
        _ = chord.update(pressed: false, at: 3.1)
        _ = chord.update(pressed: true, at: 4)
        check(chord.update(pressed: true, at: 5), "chord again after release")

        var panel = PanelState()
        check(!panel.isOpen && !panel.back() && !panel.close(), "closed panel")
        panel.show(.info)
        check(!panel.isOpen, "a closed panel has no pages")
        check(panel.open() && !panel.open() && panel.page == .main, "opens once")
        panel.show(.quality)
        check(!panel.back() && panel.page == .main, "menu goes back a level")
        check(panel.back() && !panel.isOpen, "menu closes the panel")

        if failures > 0 { exit(1) }
        print("RemotePointerTest: ok")
    }
}
