@main enum GameInputGateTest {
    static func main() {
        var gate = GameInputGate()
        func check(_ keys: Int, _ buttons: Int, _ now: Double, _ expected: (Int,Int)) {
            let actual = gate.receive(keys:keys, buttons:buttons, active:true, now:now)
            precondition(actual != nil && actual! == expected)
        }
        check(17, 3, 0, (17,3))
        precondition(gate.needsRelease(active:false, now:0.03))
        check(17, 3, 0.05, (0,0))
        check(18, 1, 0.08, (2,0))
        check(19, 3, 0.11, (3,2))
        check(0, 0, 0.14, (0,0))
        check(17, 3, 0.18, (17,3))
        precondition(gate.receive(keys:64, buttons:2, active:false, now:0.22) == nil)
        check(65, 3, 0.24, (1,1))
        check(0, 0, 0.25, (0,0))
        check(127, 3, 0.28, (127,3))
        precondition(!gate.needsRelease(active:true, now:0.38))
        precondition(gate.needsRelease(active:true, now:0.41))
        check(127, 3, 0.44, (0,0))
        check(0, 0, 0.46, (0,0))
        check(16, 1, 0.48, (16,1))
        check(48, 3, 1.20, (32,2))
        check(0, 0, 1.21, (0,0))
        check(16, 1, 5.0, (16,1))
        precondition(gate.access(trusted:true,display:true,running:true,focused:false) == .background)
        precondition(gate.access(trusted:true,display:true,running:true,focused:true) == .active)
        check(17,3,5.01,(1,2))
        for loss in 0..<3 {
            var session = GameInputGate()
            precondition(session.receive(keys:127,buttons:3,active:true,now:0) != nil)
            precondition(session.access(trusted:loss != 0,display:loss != 1,running:loss != 2,focused:false) == .revoked)
            precondition(session.access(trusted:true,display:true,running:true,focused:true) == .revoked)
            precondition(session.needsRelease(active:true,now:0.01))
            precondition(session.receive(keys:0,buttons:0,active:true,now:0.02) == nil)
            precondition(session.receive(keys:127,buttons:3,active:true,now:0.03) == nil)
        }
        print("OK permanent lease revocation on lost accessibility, display or process")
        print("OK focus, held inputs, independent rearming and delayed watchdog")
    }
}
