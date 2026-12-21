#!/bin/sh
# Append an extension to a temporary copy to drive private UI events using an
# anonymous pipe. Never start the host, contact peers or read the keychain.
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cat macos/Host.swift > "$work/Host.swift"
cat >> "$work/Host.swift" <<'SWIFT'
extension HostPanel {
    func exerciseDeviceApproval() {
        let channel = Pipe()
        pipe = channel.fileHandleForWriting
        let input = channel.fileHandleForReading
        func response(_ expected:String?) {
            var fd = pollfd(fd:input.fileDescriptor,events:Int16(POLLIN),revents:0)
            let ready = poll(&fd,1,0)
            guard let expected else { precondition(ready == 0); return }
            precondition(ready == 1)
            precondition(String(decoding:input.availableData,as:UTF8.self) == expected + "\n")
            precondition(requestDeadline == nil && code.stringValue.isEmpty)
            precondition(!caption.isHidden && allowControl.isHidden && allowControl.state == .off)
            precondition(approve.isHidden && deny.isHidden)
        }
        func request(_ digits:String) {
            event("request fd12::7 " + digits)
            precondition(!approve.isHidden && !deny.isHidden && code.stringValue == digits)
            precondition(allowControl.state == .off)
        }
        application = NSRunningApplication.current
        request("001234")
        precondition(!allowControl.isHidden && caption.isHidden)
        precondition(allowControl.fittingSize.width <= allowControl.frame.width)
        approve.performClick(nil)
        response("view 001234")
        request("112233")
        allowControl.performClick(nil)
        approve.performClick(nil)
        response("desktop 112233")
        answer(approve)
        response(nil)
        request("334455")
        allowControl.state = .on
        request("445566")
        answer(approve)
        response("view 445566")
        request("556677")
        allowControl.state = .on
        answer(deny)
        response("deny 556677")
        request("667788")
        allowControl.state = .on
        requestDeadline = .now()
        answer(approve)
        response("deny 667788")
        request("778899")
        allowControl.state = .on
        application = nil
        answer(approve)
        response("deny 778899")
        request("889900")
        precondition(allowControl.isHidden)
        allowControl.state = .on
        answer(approve)
        response("view 889900")
        request("990011")
        clear()
        answer(approve)
        response(nil)
        for invalid in ["12","abcdef","1234567","１２３４５６"] {
            event("request 127.0.0.1 " + invalid)
            precondition(approve.isHidden && requestDeadline == nil)
            answer(approve)
            response(nil)
        }
        let revision = String(repeating:"a",count:64)
        let a = ["id":"mac-screen-1111111111abcdef","profile":"Desktop","revision":revision,"name":"iPhone"]
        let b = ["id":"mac-screen-2222222222abcdef","profile":"Desktop","revision":revision]
        let viewer = ["id":"mac-screen","profile":"View","revision":revision]
        let initial = refreshID
        applyRoster([a,b,viewer],version:initial)
        precondition(rosterReady && devices.numberOfItems == 3 && Set(devices.itemTitles).count == 3)
        precondition(devices.itemTitle(at: 0).contains("iPhone"))
        precondition(roomButton.isEnabled && revoke.isEnabled && rename.isEnabled)
        // Exercise Artemis 4-digit PIN pairing flow alongside legacy 6-digit approval.
        event("pin-request 192.168.1.10 NotebookSala")
        precondition(pinRequestPending && hasPendingRequest && pinTitle.stringValue.contains("NotebookSala"))
        pinField.stringValue = "12"
        confirmPin()
        response(nil)
        precondition(pinRequestPending)
        pinField.stringValue = "4829"
        pinAllowControl.state = .on
        confirmPin()
        response("pin 4829")
        precondition(!pinRequestPending)
        event("pin-request 192.168.1.10 Tablet")
        pinField.stringValue = "0102"
        pinAllowControl.state = .off
        confirmPin()
        response("pin-view 0102")
        event("pin-request 192.168.1.10 Celular")
        denyPin()
        response("pin-deny")
        precondition(!pinRequestPending)
        devices.selectItem(at:0)
        precondition(stillSelected(a,initial))
        devices.selectItem(at:1)
        precondition(!stillSelected(a,initial) && stillSelected(b,initial))
        refreshID = UUID()
        applyRoster(nil,version:refreshID)
        precondition(!rosterReady && !roomButton.isEnabled && !revoke.isEnabled && !rename.isEnabled)
        precondition(devices.selectedItem?.representedObject == nil)
        applyRoster([a,b],version:initial)
        precondition(!rosterReady && !stillSelected(b,initial))
        applyRoster([a,a],version:refreshID)
        precondition(!rosterReady && !devices.isEnabled)
        applyRoster([["id":"mac-screen","profile":"Desktop"]],version:refreshID)
        precondition(!rosterReady)
        applyRoster([viewer],version:refreshID)
        precondition(rosterReady && devices.title.hasPrefix("visualizar"))
        precondition(stillSelected(viewer,refreshID) && !stillSelected(viewer,initial))
        let child = Process(), commands = Pipe()
        child.executableURL = Bundle.main.executableURL
        child.arguments = ["--ignore-quit"]
        child.standardInput = commands
        try! child.run()
        process = child
        pipe = commands.fileHandleForWriting
        stop()
        precondition(process == nil && pipe == nil)
        let deadline = Date().addingTimeInterval(5)
        while child.isRunning && Date() < deadline {
            RunLoop.main.run(until:Date().addingTimeInterval(0.05))
        }
        precondition(!child.isRunning && child.terminationReason == .uncaughtSignal && child.terminationStatus == SIGTERM)
        print("OK host stop terminates unresponsive service")
        print("OK failed refresh, stale confirmation, duplicate labels, malformed and renewed records")
        print("OK per-device view by default, explicit control, refusal, stale request, timeout, target loss and invalid codes")
    }
}
@main struct DeviceAccessTest {
    static func main() {
        if CommandLine.arguments.last == "--ignore-quit" {
            guard readLine() == "quit" else { exit(1) }
            Thread.sleep(forTimeInterval:8)
            exit(2)
        }
        _ = NSApplication.shared
        HostPanel().exerciseDeviceApproval()
    }
}
SWIFT
swiftc "$work/Host.swift" macos/Room.swift macos/StreamAddress.swift -o "$work/test"
"$work/test"
