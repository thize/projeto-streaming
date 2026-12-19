import AppKit
import ApplicationServices

guard CommandLine.arguments.count == 2, let pid = Int32(CommandLine.arguments[1]), pid > 1,
      let game = NSRunningApplication(processIdentifier: pid), AXIsProcessTrusted() else { exit(2) }
let keys: [CGKeyCode] = [13,0,1,2,49,14,3]
var held = 0, buttons = 0
var last = ProcessInfo.processInfo.systemUptime
func apply(_ next:Int, _ clicks:Int, _ dx:Int, _ dy:Int, _ absolute:Bool) {
    guard !game.isTerminated else { exit(0) }
    for i in keys.indices where ((held ^ next) & (1 << i)) != 0 {
        CGEvent(keyboardEventSource: nil, virtualKey: keys[i], keyDown: next & (1 << i) != 0)?.postToPid(pid)
    }
    held = next
    let screen = CGDisplayBounds(CGMainDisplayID())
    let origin = CGEvent(source: nil)?.location ?? .zero
    let point = absolute ? CGPoint(x: screen.minX + CGFloat(dx) * (screen.width - 1) / 65535,
                                    y: screen.minY + CGFloat(dy) * (screen.height - 1) / 65535)
                         : CGPoint(x: origin.x + CGFloat(dx), y: origin.y + CGFloat(dy))
    if absolute || dx != 0 || dy != 0 {
        let kind: CGEventType = buttons & 1 != 0 ? .leftMouseDragged : (buttons & 2 != 0 ? .rightMouseDragged : .mouseMoved)
        let event = CGEvent(mouseEventSource:nil, mouseType:kind, mouseCursorPosition:point, mouseButton:.left)
        if !absolute {
            event?.setIntegerValueField(.mouseEventDeltaX, value:Int64(dx))
            event?.setIntegerValueField(.mouseEventDeltaY, value:Int64(dy))
        }
        event?.postToPid(pid)
    }
    for i in 0...1 where ((buttons ^ clicks) & (1 << i)) != 0 {
        let down = clicks & (1 << i) != 0
        let kind: CGEventType = i == 0 ? (down ? .leftMouseDown : .leftMouseUp) : (down ? .rightMouseDown : .rightMouseUp)
        CGEvent(mouseEventSource:nil, mouseType:kind, mouseCursorPosition:point, mouseButton:i == 0 ? .left : .right)?.postToPid(pid)
    }
    buttons = clicks
}
func releaseAll(){ if held != 0 || buttons != 0 { apply(0,0,0,0,false) } }
let timer = DispatchSource.makeTimerSource(queue:.main)
timer.schedule(deadline:.now(),repeating:.milliseconds(30))
timer.setEventHandler {
    guard AXIsProcessTrusted(), !game.isTerminated else { releaseAll(); exit(3) }
    if !game.isActive || ProcessInfo.processInfo.systemUptime - last > 0.12 { releaseAll() }
}
timer.resume()
DispatchQueue.global().async {
    while let line = readLine() {
        let x = line.split(separator:" ").compactMap { Int($0) }
        guard x.count == 5 else { continue }
        DispatchQueue.main.sync {
            guard game.isActive && AXIsProcessTrusted() else { releaseAll(); return }
            last = ProcessInfo.processInfo.systemUptime
            apply(x[0],x[1],x[3],x[4],x[2] == 1)
        }
    }
    DispatchQueue.main.async { releaseAll(); exit(0) }
}
dispatchMain()
