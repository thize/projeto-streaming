@main enum InputStateTest {
    static func main() {
        func map(_ x: Double, _ y: Double) -> DirectStroke.Point? {
            DirectStroke.map(x:x, y:y, width:320, height:500, videoWidth:1600, videoHeight:900)
        }
        let center = DirectStroke.Point(x:32767, y:32767)
        precondition(map(160,250) == center)
        precondition(map(0,160) == .init(x:0,y:0) && map(320,340) == .init(x:65535,y:65535))
        precondition(map(160,159) == nil && map(160,341) == nil && map(.nan,200) == nil)
        precondition(DirectStroke.map(x:99,y:100,width:400,height:200,videoWidth:1,videoHeight:1) == nil)
        precondition(DirectStroke.map(x:0,y:0,width:0,height:200,videoWidth:1,videoHeight:1) == nil)
        var finger = DirectStroke()
        precondition(finger.begin(nil) == nil && finger.move(center) == nil)
        precondition(finger.begin(center) == center && finger.move(map(320,340)) == map(320,340))
        precondition(finger.move(nil) == map(320,340) && finger.last == nil)
        precondition(finger.move(center) == nil && finger.finish() == nil)
        precondition(finger.begin(center) == center && finger.finish() == center && finger.last == nil)
        print("OK direct touch, letterbox, pillarbox, edge release and cancelled drag")
        var stroke = TouchpadStroke()
        precondition(stroke.move(1,2) == nil)
        stroke.begin(drag:false)
        precondition(stroke.move(0.4,-0.4) == HardwareInput())
        precondition(stroke.move(0.8,-0.8) == HardwareInput(dx:1,dy:-1))
        precondition(stroke.move(.nan,.infinity) == nil)
        precondition(stroke.move(2,-1) == HardwareInput(dx:3,dy:-1))
        precondition(stroke.finish() == HardwareInput())
        stroke.begin(drag:true)
        precondition(stroke.move(0,0) == HardwareInput(clicks:1))
        precondition(stroke.move(-4,1) == HardwareInput(clicks:1,dx:-8,dy:2))
        precondition(stroke.finish() == HardwareInput())
        precondition(stroke.finish() == nil && stroke.move(1,2) == nil)
        print("OK touchpad drag, fractional motion, cancellation and release")
        var wheel = ScrollStroke()
        typealias Turn = ScrollStroke.Turn
        precondition(abs(ScrollStroke.rate(width:393,height:700,videoWidth:1965,videoHeight:1000)-6) < 1e-9)
        precondition(ScrollStroke.rate(width:0,height:700,videoWidth:1,videoHeight:1) == 2.4)
        precondition(ScrollStroke.rate(width:4000,height:4000,videoWidth:100,videoHeight:100) == 1)
        // The content follows the fingers: down brings what is above. Small steps add up.
        wheel.begin(rate:2.5)
        precondition(wheel.move(0,3) == nil && wheel.move(1,3) == Turn(vertical:15))
        precondition(wheel.move(1,0.2) == nil && wheel.move(0,0.2) == Turn(vertical:1))
        precondition(wheel.move(0,-10) == Turn(vertical:-25) && wheel.move(.nan,1) == nil)
        precondition(wheel.move(0,5000) == Turn(vertical:2400))
        wheel.begin(rate:2)
        precondition(wheel.move(-20,3) == Turn(horizontal:40) && wheel.move(10,90) == Turn(horizontal:-20))
        wheel.begin(rate:2)
        precondition(wheel.move(10,10) == Turn(vertical:20,horizontal:-20))
        precondition(!wheel.release(40,40))
        wheel.begin(rate:1)
        precondition(!wheel.release(0,900))
        precondition(wheel.move(0,-10) == Turn(vertical:-10) && wheel.release(500,-1000))
        var far = 0, frames = 0
        while let step = wheel.coast(1.0/60) {
            if let step {
                precondition(step.vertical < 0 && step.horizontal == 0)
                far -= Int(step.vertical)
            }
            frames += 1
        }
        precondition((480...500).contains(far) && (90...150).contains(frames), "\(far) \(frames)")
        print("OK two-finger scroll, direction, straight line, fractions and flick")
        var gate = InputLatch()
        var game = HardwareInput(keys:16, clicks:1, dx:14)
        game.directions(horizontal:-1,vertical:1)
        precondition(game.keys == 19)
        precondition(gate.filter(game) == game)
        gate.reset()
        precondition(gate.filter(game) == HardwareInput())
        game.keys |= 32
        game.clicks |= 2
        game.dy = 12
        precondition(gate.filter(game) == HardwareInput(keys:32,clicks:2))
        game.keys = 0
        game.clicks = 0
        precondition(gate.filter(game) == HardwareInput())
        game.keys = 19
        game.clicks = 1
        precondition(gate.filter(game) == HardwareInput(keys:19,clicks:1))
        precondition(gate.filter(HardwareInput()) == HardwareInput())
        precondition(gate.filter(game) == game)
        precondition(HardwareInput.delta(.nan) == 0 && HardwareInput.delta(.infinity) == 0)
        precondition(HardwareInput.delta(0.15) == 0 && HardwareInput.delta(-2) == -22)
        var dpad = HardwareInput()
        dpad.directions(horizontal:1,vertical:-1)
        precondition(dpad.keys == 12)
        final class Device {}
        let first = Device(), second = Device(), keyboard = Device()
        var pad = DeviceInput<Device>()
        var typing = DeviceInput<Device>()
        let empty = HardwareInput()
        let jump = HardwareInput(keys:16)
        let firing = HardwareInput(keys:16, clicks:1, dx:20)
        precondition(pad.sample([first,second]) { _ in firing } == empty)
        precondition(pad.sample([first]) { _ in empty } == empty)
        precondition(pad.sample([second,first]) { $0 === first ? firing : empty } == firing)
        precondition(typing.sample([keyboard]) { _ in empty } == empty)
        pad.reset()
        typing.reset()
        precondition(pad.sample([first]) { _ in firing } == empty)
        precondition(typing.sample([keyboard]) { _ in empty } == empty)
        let key = typing.sample([keyboard]) { _ in jump }
        precondition(pad.sample([first]) { _ in firing }.combiningKeys(key) == jump)
        precondition(pad.sample([second]) { _ in firing }.combiningKeys(key) == jump)
        precondition(pad.sample([second]) { _ in empty } == empty)
        precondition(pad.sample([second]) { _ in firing } == firing)
        precondition(pad.sample([]) { _ in fatalError() }.combiningKeys(key) == jump)
        precondition(pad.sample([second]) { _ in firing } == empty)
        precondition(typing.sample([]) { _ in fatalError() } == empty)
        precondition(typing.sample([keyboard]) { _ in jump } == empty)
        print("OK stable selection, replacement, overlapping inputs and reconnect")
        print("OK directions, dead zones, independent release and focus recovery")
    }
}
