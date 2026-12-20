import AppKit

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let panel = NSWindow(contentRect: NSRect(x: 0,y: 0,width: 480,height: 320), styleMask: .borderless, backing: .buffered, defer: false)
let red = CommandLine.arguments[1] == "red"
panel.backgroundColor = red ? .red : .blue
panel.center()
panel.setFrameOrigin(NSPoint(x: panel.frame.minX + (red ? -250 : 250), y: panel.frame.minY))
panel.orderFrontRegardless()
var bright = false
let pulse = Timer.scheduledTimer(withTimeInterval: 0.05, repeats: true) { _ in
    bright.toggle()
    let v: CGFloat = bright ? 1 : 0.65
    panel.backgroundColor = NSColor(deviceRed: red ? v : 0, green: 0, blue: red ? 0 : v, alpha: 1)
}
app.run()
