
// Compiled only by test-library.sh, in the same file as HostPanel.
extension HostPanel {
    struct TestFailure: Error, CustomStringConvertible {
        let description: String
        init(_ reason: String) { description = reason }
    }

    func exerciseLibrary(_ url: URL, _ id: String) throws {
        guard id.hasPrefix("local.stream.fixture."), let identity = AppIdentity(url),
              identity.bundle == id, url.lastPathComponent == "Fixture.app",
              url.deletingLastPathComponent() == Bundle.main.executableURL!.deletingLastPathComponent().resolvingSymlinksInPath()
        else { throw TestFailure("unexpected fixture") }
        func wait(_ label: String, _ ready: () -> Bool) throws {
            let limit = Date().addingTimeInterval(8)
            while !ready() {
                guard Date() < limit else { throw TestFailure(label) }
                RunLoop.main.run(until:Date().addingTimeInterval(0.03))
            }
        }
        func fixtures() -> [NSRunningApplication] {
            NSRunningApplication.runningApplications(withBundleIdentifier:id).filter {
                !$0.isTerminated && $0.bundleURL?.resolvingSymlinksInPath() == url &&
                $0.executableURL?.resolvingSymlinksInPath() == identity.executable
            }
        }
        guard fixtures().isEmpty else { throw TestFailure("fixture already present") }
        let worker = Process(), commands = Pipe(), output = Pipe()
        worker.executableURL = Bundle.main.executableURL
        worker.arguments = ["--standby"]
        worker.standardInput = commands
        try worker.run()
        defer {
            endAppSession()
            commands.fileHandleForWriting.closeFile()
            worker.waitUntilExit()
            for app in fixtures() { _ = app.terminate() }
        }
        process = worker
        pipe = output.fileHandleForWriting
        application = NSRunningApplication.current
        isolate.state = .off
        urls = [url]
        identities = [identity]
        let input = output.fileHandleForReading
        var buffer = Data()
        func frame(_ nonce: String) throws -> Data {
            writeQueue.sync {}
            if !buffer.contains(10) {
                var descriptor = pollfd(fd:input.fileDescriptor,events:Int16(POLLIN),revents:0)
                guard poll(&descriptor,1,1000) == 1 else { throw TestFailure("no library frame") }
                buffer.append(input.availableData)
            }
            guard let end = buffer.firstIndex(of:10) else { throw TestFailure("missing newline") }
            let parts = String(decoding:buffer[..<end],as:UTF8.self).split(separator:" ")
            buffer.removeSubrange(...end)
            guard parts.count == 3, String(parts[0]) == nonce, parts[1] == "16",
                  let data = Data(base64Encoded:String(parts[2])) else { throw TestFailure("bad frame") }
            return data
        }
        func state(_ expected: String, _ owned: [Int], _ running: [Int] = [0]) throws {
            let snapshot = try JSONDecoder().decode(AppState.self,from:frame(nonce!))
            guard snapshot == AppState(running:running,owned:owned,result:expected,index:expected == "state" ? -1 : 0)
            else { throw TestFailure("expected \(expected), received \(snapshot)") }
        }
        func begin(_ session: String, owned: [Int]) throws {
            event("extras 16 " + session)
            guard try JSONDecoder().decode([String].self,from:frame(session)) == ["Fixture.app"] else {
                throw TestFailure("wrong names")
            }
            try state("state",owned)
        }
        func action(_ byte: Int, confirmed: Bool) throws {
            guard let request = apps.request(byte,count:1,running:runningApps()) else { throw TestFailure("bad request") }
            performApp(request,confirmed:confirmed)
        }

        let config = NSWorkspace.OpenConfiguration()
        config.promptsUserIfNeeded = false
        config.activates = false
        NSWorkspace.shared.openApplication(at:url,configuration:config) { _,_ in }
        try wait("preexisting fixture") { fixtures().count == 1 && self.runningApps()[0] != nil }
        let original = fixtures()[0]
        try begin("101",owned:[])
        // This request must be rejected before the product can display a sheet.
        event("extra 16 IA==")
        try state("unavailable",[])
        guard !original.isTerminated, appAlert == nil, original.terminate() else { throw TestFailure("foreign close") }
        try wait("preexisting exit") { original.isTerminated && self.runningApps().isEmpty }
        reportApps()
        try state("state",[],[])
        try action(0,confirmed:false)
        try state("denied",[],[])
        try action(0,confirmed:true)
        try wait("open callback") { self.opening == nil }
        try state("opened",[0])
        guard let opened = fixtures().first, opened.processIdentifier != original.processIdentifier else {
            throw TestFailure("missing new instance")
        }
        try wait("launch completed") { opened.isFinishedLaunching }
        try begin("102",owned:[0])
        try action(0,confirmed:true)
        try state("resumed",[0])
        guard fixtures().count == 1, runningApps()[0]?.pid == opened.processIdentifier,
              application == NSRunningApplication.current else { throw TestFailure("retargeted") }
        try action(32,confirmed:false)
        try state("denied",[0])
        try action(32,confirmed:true)
        try state("closing",[0])
        try wait("normal termination") { opened.isTerminated && self.runningApps().isEmpty }
        reportApps()
        try state("closed",[],[])
        print("OK fixture only, preexisting refused, new PID, reconnect, resume same PID, deny and normal close")
    }
}

@main struct LibraryTest {
    static func main() {
        if CommandLine.arguments.dropFirst().first == "--standby" {
            _ = FileHandle.standardInput.readDataToEndOfFile()
            return
        }
        _ = NSApplication.shared
        do {
            try HostPanel().exerciseLibrary(URL(fileURLWithPath:CommandLine.arguments[1],isDirectory:true).resolvingSymlinksInPath(),CommandLine.arguments[2])
        } catch {
            fputs("Library test failed: \(error)\n",stderr)
            exit(1)
        }
    }
}
