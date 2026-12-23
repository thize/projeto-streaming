import AppKit
import ApplicationServices

guard CommandLine.arguments.count == 2, let pid = Int32(CommandLine.arguments[1]),
      pid == 0 || pid > 1 else {
    FileHandle.standardError.write(Data("INPUT_ERROR=invalid_arguments\n".utf8))
    exit(2)
}
guard AXIsProcessTrusted() else {
    FileHandle.standardError.write(Data("INPUT_ERROR=accessibility_denied\n".utf8))
    exit(2)
}
let desktopMode = (pid == 0)
let game: NSRunningApplication? = desktopMode ? nil : NSRunningApplication(processIdentifier: pid)
if !desktopMode && game == nil { exit(2) }
var displayID = ProcessInfo.processInfo.environment["STREAM_MAC_DISPLAY"].flatMap(UInt32.init) ?? CGMainDisplayID()
let keys: [CGKeyCode] = [13,0,1,2,49,14,3]
let pcScan: [UInt8] = [
    0x1e,0x1f,0x20,0x21,0x23,0x22,0x2c,0x2d,0x2e,0x2f,0x56,0x30,0x10,0x11,0x12,0x13,
    0x15,0x14,0x02,0x03,0x04,0x05,0x07,0x06,0x0d,0x0a,0x08,0x0c,0x09,0x0b,0x1b,0x18,
    0x16,0x1a,0x17,0x19,0x1c,0x26,0x24,0x28,0x25,0x27,0x2b,0x33,0x35,0x31,0x32,0x34,
    0x0f,0x39,0x29,0x0e,0,0x01,0xdc,0xdb,0x2a,0x3a,0x38,0x1d,0x36,0xb8,0x9d,0,
    0x68,0x53,0,0x37,0,0x4e,0,0x45,0xb0,0xae,0xa0,0xb5,0x9c,0,0x4a,0x69,
    0x6a,0x0d,0x52,0x4f,0x50,0x51,0x4b,0x4c,0x4d,0x47,0x6b,0x48,0x49,0x7d,0x73,0x7e,
    0x3f,0x40,0x41,0x3d,0x42,0x43,0,0x57,0,0x64,0x67,0x65,0,0x44,0xdd,0x58,
    0,0x66,0xd2,0xc7,0xc9,0xd3,0x3e,0xcf,0x3c,0xd1,0x3b,0xcb,0xcd,0xd0,0xc8,0
]
var scanToMacKey = [UInt8: CGKeyCode]()
for (idx, sc) in pcScan.enumerated() where sc != 0 && scanToMacKey[sc] == nil {
    scanToMacKey[sc] = CGKeyCode(idx)
}
var held = 0, buttons = 0
var heldScans = Set<UInt8>()
var lastDesktopKeyAt: Double? = nil
var modFlags: CGEventFlags = []
var gate = GameInputGate()
var clickCounter = ClickCounter()
var scrollY = ScrollRemainder(), scrollX = ScrollRemainder()

func isModifierScan(_ scan: UInt8) -> Bool {
    switch scan {
    case 0x2a, 0x36, 0x1d, 0x9d, 0x38, 0xb8, 0xdb, 0xdc: return true
    default: return false
    }
}
func recomputeModFlags() -> CGEventFlags {
    var flags: UInt64 = 0
    if heldScans.contains(0x1d) { flags |= CGEventFlags.maskControl.rawValue | 0x00000001 }
    if heldScans.contains(0x9d) { flags |= CGEventFlags.maskControl.rawValue | 0x00002000 }
    if heldScans.contains(0x2a) { flags |= CGEventFlags.maskShift.rawValue | 0x00000002 }
    if heldScans.contains(0x36) { flags |= CGEventFlags.maskShift.rawValue | 0x00000004 }
    if heldScans.contains(0x38) { flags |= CGEventFlags.maskAlternate.rawValue | 0x00000020 }
    if heldScans.contains(0xb8) { flags |= CGEventFlags.maskAlternate.rawValue | 0x00000040 }
    if heldScans.contains(0xdb) { flags |= CGEventFlags.maskCommand.rawValue | 0x00000008 }
    if heldScans.contains(0xdc) { flags |= CGEventFlags.maskCommand.rawValue | 0x00000010 }
    return CGEventFlags(rawValue: flags)
}
func postEvent(_ event: CGEvent?) {
    guard let event else { return }
    if desktopMode { event.post(tap: .cghidEventTap) }
    else if let game, !game.isTerminated { event.postToPid(pid) }
}
func applyDesktopKey(_ action: Int, _ scan: UInt8) {
    if action == 2 {
        releaseAllKeys()
        return
    }
    if action == 3 {
        lastDesktopKeyAt = ProcessInfo.processInfo.systemUptime
        return
    }
    guard let keyCode = scanToMacKey[scan] else { return }
    lastDesktopKeyAt = ProcessInfo.processInfo.systemUptime
    let down = (action == 1)
    if down { heldScans.insert(scan) } else { heldScans.remove(scan) }
    modFlags = recomputeModFlags()
    if let ev = CGEvent(keyboardEventSource: nil, virtualKey: keyCode, keyDown: down) {
        if isModifierScan(scan) { ev.type = .flagsChanged }
        ev.flags = modFlags
        postEvent(ev)
    }
}
func releaseAllKeys() {
    let all = Array(heldScans)
    let nonMods = all.filter { !isModifierScan($0) }
    let mods = all.filter { isModifierScan($0) }
    for sc in nonMods + mods {
        heldScans.remove(sc)
        modFlags = recomputeModFlags()
        if let keyCode = scanToMacKey[sc],
           let ev = CGEvent(keyboardEventSource: nil, virtualKey: keyCode, keyDown: false) {
            if isModifierScan(sc) { ev.type = .flagsChanged }
            ev.flags = modFlags
            postEvent(ev)
        }
    }
    heldScans.removeAll()
    modFlags = []
    lastDesktopKeyAt = nil
}
func applyScroll(_ dy: Int, _ dx: Int) {
    let ev = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2,
                     wheel1: Int32(scrollY.take(dy)), wheel2: Int32(scrollX.take(-dx)), wheel3: 0)
    postEvent(ev)
}
func mouseEvent(_ kind: CGEventType, _ point: CGPoint, _ button: Int?) -> CGEvent? {
    let index = button ?? 0
    let event = CGEvent(mouseEventSource:nil, mouseType:kind, mouseCursorPosition:point,
                        mouseButton:index == 0 ? .left : index == 1 ? .right : .center)
    if let button {
        if button > 1 { event?.setIntegerValueField(.mouseEventButtonNumber, value:Int64(button)) }
        event?.setIntegerValueField(.mouseEventClickState, value:Int64(clickCounter.count(button:button)))
    }
    return event
}
func apply(_ next:Int, _ clicks:Int, _ dx:Int, _ dy:Int, _ absolute:Bool) {
    if let game, game.isTerminated { exit(0) }
    for i in keys.indices where ((held ^ next) & (1 << i)) != 0 {
        postEvent(CGEvent(keyboardEventSource: nil, virtualKey: keys[i], keyDown: next & (1 << i) != 0))
    }
    held = next
    let screen = CGDisplayBounds(displayID)
    let origin = CGEvent(source: nil)?.location ?? .zero
    let point = absolute ? CGPoint(x: screen.minX + CGFloat(dx) * (screen.width - 1) / 65535,
                                    y: screen.minY + CGFloat(dy) * (screen.height - 1) / 65535)
                         : CGPoint(x: origin.x + CGFloat(dx), y: origin.y + CGFloat(dy))
    if absolute || dx != 0 || dy != 0 {
        // Bit i is mouse button i: left, right, middle and the two side buttons.
        let dragged = (0...4).first { buttons & (1 << $0) != 0 }
        let kind: CGEventType = dragged == nil ? .mouseMoved
            : dragged == 0 ? .leftMouseDragged : dragged == 1 ? .rightMouseDragged : .otherMouseDragged
        let event = mouseEvent(kind, point, dragged)
        if !absolute {
            event?.setIntegerValueField(.mouseEventDeltaX, value:Int64(dx))
            event?.setIntegerValueField(.mouseEventDeltaY, value:Int64(dy))
        }
        postEvent(event)
    }
    for i in 0...4 where ((buttons ^ clicks) & (1 << i)) != 0 {
        let down = clicks & (1 << i) != 0
        let kind: CGEventType = i == 0 ? (down ? .leftMouseDown : .leftMouseUp)
            : i == 1 ? (down ? .rightMouseDown : .rightMouseUp) : (down ? .otherMouseDown : .otherMouseUp)
        if down {
            clickCounter.press(button:i, x:point.x, y:point.y, now:ProcessInfo.processInfo.systemUptime,
                               interval:NSEvent.doubleClickInterval)
        }
        postEvent(mouseEvent(kind, point, i))
    }
    buttons = clicks
}
func releaseAll(){
    if held != 0 || buttons != 0 { apply(0,0,0,0,false) }
    if !heldScans.isEmpty { releaseAllKeys() }
}
func checkAccess() -> Bool {
    let running = desktopMode ? true : (game?.isTerminated == false)
    let focused = desktopMode ? true : (game?.isActive == true)
    switch gate.access(trusted:AXIsProcessTrusted(), display:CGDisplayIsActive(displayID) != 0,
                       running:running, focused:focused) {
    case .revoked: releaseAll(); exit(3)
    case .background: releaseAll(); return false
    case .active: return true
    }
}
let timer = DispatchSource.makeTimerSource(queue:.main)
timer.schedule(deadline:.now(),repeating:.milliseconds(30))
timer.setEventHandler {
    guard checkAccess() else { return }
    let now = ProcessInfo.processInfo.systemUptime
    if desktopMode {
        if gate.needsRelease(active:true, now:now) {
            if held != 0 || buttons != 0 { apply(0,0,0,0,false) }
        }
        if !heldScans.isEmpty, let at = lastDesktopKeyAt, now - at >= 0.500 {
            releaseAllKeys()
        }
    } else if gate.needsRelease(active:true, now:now) {
        releaseAll()
    }
}
timer.resume()
DispatchQueue.global().async {
    while let line = readLine() {
        let parts = line.split(separator:" ")
        if parts.count == 3 && parts[0] == "K", let action = Int(parts[1]), let sc = UInt8(parts[2]) {
            DispatchQueue.main.sync {
                guard checkAccess() else { return }
                applyDesktopKey(action, sc)
            }
            continue
        }
        if parts.count == 3 && parts[0] == "W", let dy = Int(parts[1]), let dx = Int(parts[2]) {
            DispatchQueue.main.sync {
                guard checkAccess() else { return }
                applyScroll(dy, dx)
            }
            continue
        }
        if parts.count == 2 && parts[0] == "D", let id = UInt32(parts[1]) {
            // An inactive display would end the lease, so keep the first choice then.
            DispatchQueue.main.sync { if CGDisplayIsActive(id) != 0 { displayID = id } }
            continue
        }
        let x = parts.compactMap { Int($0) }
        guard x.count == 5 else { continue }
        DispatchQueue.main.sync {
            let active = checkAccess()
            guard let next = gate.receive(keys:x[0], buttons:x[1], active:active, now:ProcessInfo.processInfo.systemUptime)
            else { releaseAll(); return }
            apply(next.keys,next.buttons,x[3],x[4],x[2] == 1)
        }
    }
    DispatchQueue.main.async { releaseAll(); exit(0) }
}
dispatchMain()
