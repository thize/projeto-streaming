#!/bin/sh
# Exercise RoomPanel using fake permission readings and a stdin-only child.
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cat macos/Room.swift > "$work/Room.swift"
cat >> "$work/Room.swift" <<'SWIFT'

extension RoomPanel {
    static func testPermissions() {
        var capture = false, input = false
        var captureChecks = 0, inputChecks = 0
        let panel = RoomPanel(devices:[
            Device(id:"a",label:"A",control:true),Device(id:"b",label:"B",control:false)
        ],address:"127.0.0.1",display:"1",name:"Fixture",apps:[.current],
          executable:Bundle.main.executableURL!,environment:[:],
          canCapture:{ captureChecks += 1; return capture },
          canControl:{ inputChecks += 1; return input })
        panel.slots[0].device.selectItem(at:1)
        panel.slots[1].device.selectItem(at:2)
        func verifyStop(_ child:Process,_ reason:String) {
            let deadline = Date().addingTimeInterval(4)
            while (panel.active || child.isRunning) && Date()<deadline {
                RunLoop.main.run(until:Date().addingTimeInterval(0.05))
            }
            precondition(!panel.active && !child.isRunning && child.terminationStatus == 0)
            precondition(panel.watch == nil && panel.commands == nil && panel.owner.isEmpty)
            precondition(panel.joined.isEmpty && panel.selectedApps.isEmpty)
            precondition(panel.control.state == .off && panel.audio.state == .off)
            precondition(panel.action.title == "Abrir sala" && panel.message.stringValue.contains(reason))
        }
        panel.toggle()
        precondition(panel.checkRoom() && captureChecks == 0 && inputChecks == 0)
        let demo = panel.process!
        let commands = panel.commands
        let channel = Pipe()
        panel.commands = channel.fileHandleForWriting
        func expect(_ command: String? = nil) {
            let input = channel.fileHandleForReading
            var fd = pollfd(fd:input.fileDescriptor,events:Int16(POLLIN),revents:0)
            let ready = poll(&fd,1,0)
            guard let command else { precondition(ready == 0); return }
            precondition(ready == 1 && String(decoding:input.availableData,as:UTF8.self) == command + "\n")
        }
        panel.event("joined a")
        panel.event("joined b")
        panel.grant(panel.slots[1].grant)
        expect()
        panel.grant(panel.slots[0].grant)
        expect("grant a")
        panel.event("controller a")
        panel.grant(panel.slots[0].grant)
        expect("release")
        panel.remove(panel.slots[0].remove)
        expect("revoke a")
        precondition(panel.slots[0].grant.isHidden && panel.slots[0].remove.isHidden)
        panel.remove(panel.slots[0].remove)
        panel.grant(panel.slots[0].grant)
        expect()
        panel.event("revoked a")
        panel.removalDeadline("a",child:demo)
        precondition(panel.active)
        panel.event("joined a")
        panel.event("controller a")
        precondition(!panel.joined.contains("a") && panel.joined.contains("b") && panel.owner.isEmpty)
        panel.grant(panel.slots[0].grant)
        expect()
        panel.commands = commands
        panel.stop()
        precondition(panel.revoking.isEmpty && panel.revoked.isEmpty)
        verifyStop(demo,"demonstração")
        panel.toggle()
        let stalled = panel.process!
        panel.command("ignore-quit")
        let liveCommands = panel.commands
        panel.commands = channel.fileHandleForWriting
        panel.remove(panel.slots[0].remove)
        expect("revoke a")
        panel.commands = liveCommands
        panel.removalDeadline("a",child:demo)
        precondition(panel.active)
        panel.removalDeadline("a",child:stalled)
        precondition(!panel.active && panel.message.stringValue.contains("não confirmou"))
        panel.toggle()
        let replacement = panel.process!
        let deadline = Date().addingTimeInterval(5)
        while stalled.isRunning && Date() < deadline {
            RunLoop.main.run(until:Date().addingTimeInterval(0.05))
        }
        precondition(!stalled.isRunning && stalled.terminationReason == .uncaughtSignal)
        precondition(stalled.terminationStatus == SIGTERM && replacement.isRunning)
        precondition(panel.process === replacement)
        panel.stop()
        verifyStop(replacement,"demonstração")
        print("OK removal timeout terminates only unresponsive child, replacement quits normally")
        panel.mode.selectItem(at:1)
        panel.toggle()
        precondition(!panel.active && panel.message.stringValue.contains("Gravação de Tela"))
        capture = true
        panel.audio.state = .on
        panel.toggle()
        let screen = panel.process!
        precondition(panel.checkRoom() && inputChecks == 0)
        capture = false
        verifyStop(screen,"Gravação de Tela")
        capture = true
        panel.source.selectItem(at:1)
        panel.changed()
        panel.control.state = .on
        panel.toggle()
        precondition(!panel.active && panel.message.stringValue.contains("Acessibilidade"))
        input = true
        panel.toggle()
        let controlled = panel.process!
        panel.event("joined a")
        panel.event("controller a")
        input = false
        verifyStop(controlled,"Acessibilidade")
        panel.toggle()
        let view = panel.process!
        precondition(panel.checkRoom())
        panel.event("joined a")
        let viewCommands = panel.commands
        panel.commands = channel.fileHandleForWriting
        panel.grant(panel.slots[0].grant)
        expect()
        panel.commands = viewCommands
        capture = false
        panel.event("joined a")
        panel.grant(panel.slots[0].grant)
        precondition(!panel.active)
        verifyStop(view,"Gravação de Tela")
        // Force the exit callback to win over the periodic check.
        capture = true
        panel.toggle()
        let earlyExit = panel.process!
        panel.watch?.invalidate()
        capture = false
        panel.command("quit")
        verifyStop(earlyExit,"Gravação de Tela")
        panel.mode.selectItem(at:3)
        precondition(panel.permissionFailure()?.contains("Gravação de Tela") == true)
        panel.mode.selectItem(at:2)
        precondition(panel.permissionFailure() == nil)
        print("OK room grant, release, observer refusal, removal pending, timeout and late events")
        print("OK simulated initial denial, live screen and input loss, grant and child exit races, view-only, demos and graceful quit")
    }
}

@main struct RoomPermissionTest {
    static func main() {
        if CommandLine.arguments.count > 1 {
            // No network, devices, screens or other subprocesses.
            let command = readLine()
            if command == "ignore-quit", readLine() == "quit" {
                Thread.sleep(forTimeInterval:8)
                exit(2)
            }
            exit(command == "quit" ? 0 : 1)
        }
        _ = NSApplication.shared
        RoomPanel.testPermissions()
    }
}
SWIFT
swiftc "$work/Room.swift" macos/StreamAddress.swift -o "$work/test"
"$work/test"
