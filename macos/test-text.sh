#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cat macos/Host.swift > "$work/Host.swift"
cat >> "$work/Host.swift" <<'SWIFT'

extension HostPanel {
    func exerciseText() throws {
        let worker = Process(), input = Pipe(), output = Pipe(), replacement = Pipe()
        worker.executableURL = URL(fileURLWithPath:"/bin/cat")
        worker.standardInput = input
        worker.standardOutput = output
        try worker.run()
        process = worker
        pipe = input.fileHandleForWriting
        let value = "ação\n🔊"
        let encoded = Data(value.utf8).base64EncodedString()
        let message = "extra 1 " + encoded
        var copies = [String]()
        func copy(_ value: String) { copies.append(value) }
        func denied() {
            event(message)
            precondition(incoming == nil && receive.isHidden && destination == nil)
            composeText { fatalError("unexpected send prompt") }
            reviewText({ _ in fatalError("unexpected copy prompt") },copy:copy)
        }
        event("extras 1 42")
        denied()
        text.state = .on
        event("extras 0 42")
        denied()
        event("extras 1 invalid")
        denied()
        event("extras 1 42")
        precondition(!send.isHidden)
        for bad in [Data(), Data([0xff]),Data([97,0,98]),Data(repeating:65,count:16385)] {
            event("extra 1 " + bad.base64EncodedString())
            precondition(incoming == nil && receive.isHidden)
            if let draft = String(data:bad,encoding:.utf8) { composeText { draft } }
        }
        event("extra 1 !?")
        precondition(incoming == nil)
        event("extra 1 " + Data(repeating:65,count:16384).base64EncodedString())
        precondition(incoming?.utf8.count == 16384)
        reviewText({ _ in false },copy:copy)
        // Long text is reviewed too, and a notice does not end the channel.
        let long = String(repeating:"é",count:16385)
        event("extra 32 " + (Data([3]) + Data(long.utf8)).base64EncodedString())
        precondition(incoming == long && !receive.isHidden)
        reviewText({ $0 != long },copy:copy)
        event("extra 32 " + Data([3,97,0]).base64EncodedString())
        precondition(incoming == nil && receive.isHidden)
        // The image that comes with text goes in at once, and the text only after the review.
        board = NSPasteboard(name: NSPasteboard.Name("local.stream.test.\(UUID().uuidString)"))
        defer { board.releaseGlobally() }
        let png = HostPanel.pngSig + Data([1,2,3]), size = Data([0,0,0,UInt8(value.utf8.count)])
        event("extra 32 " + (Data([4]) + size + Data(value.utf8) + png).base64EncodedString())
        precondition(incoming == value && !receive.isHidden)
        precondition(board.data(forType:.png) == png && board.string(forType:.string) == nil)
        reviewText({ $0 != value },copy:copy)
        for bad in [Data([4,0,0,0,9,97]) + png, Data([4,0,0,0,1,0]) + png, Data([4,0,0,0,1,97])] {
            let before = board.changeCount
            event("extra 32 " + bad.base64EncodedString())
            precondition(incoming == nil && receive.isHidden && board.changeCount == before)
        }
        event("notice 16")
        precondition(state.stringValue == HostPanel.notices["16"])
        event("notice 99")
        precondition(destination != nil)
        composeText { nil }
        for change in [
            { self.event("extras 1 43") },
            { self.event("extras 1 42") },
            { self.event("extras 0 42") },
            { self.text.state = .off },
            { self.pipe = replacement.fileHandleForWriting },
            { self.process = Process() },
            { self.access.selectItem(at:1) },
            { self.clear() }
        ] as [() -> Void] {
            for sending in [true,false] {
                process = worker
                pipe = input.fileHandleForWriting
                text.state = .on
                access.selectItem(at:0)
                event("extras 1 42")
                precondition(destination != nil)
                if sending {
                    composeText { change(); return "stale" }
                } else {
                    event(message)
                    precondition(incoming == value && !receive.isHidden)
                    reviewText({ _ in change(); return true },copy:copy)
                }
            }
        }
        precondition(copies.isEmpty)
        event("extras 1 42")
        writeQueue.suspend()
        composeText { "queued" }
        event("extras 1 42")
        writeQueue.resume()
        event(message)
        reviewText({ preview in
            precondition(preview == value && copies.isEmpty)
            return true
        },copy:copy)
        precondition(copies == [value] && incoming == nil && receive.isHidden)
        composeText { value }
        writeQueue.sync {}
        try input.fileHandleForWriting.close()
        denied()
        worker.waitUntilExit()
        pipe = replacement.fileHandleForWriting
        event("extras 1 44")
        denied()
        let result = output.fileHandleForReading.readDataToEndOfFile()
        precondition(result == Data("42 1 \(encoded)\n".utf8))
        try replacement.fileHandleForWriting.close()
        precondition(replacement.fileHandleForReading.readDataToEndOfFile().isEmpty)
        print("OK text permissions, invalid payloads, refusal, channel replacement, queued revocation, one confirmed send/copy")
    }
}
@main struct TestText {
    static func main() throws {
        _ = NSApplication.shared
        try HostPanel().exerciseText()
    }
}
SWIFT
swiftc "$work/Host.swift" macos/Theme.swift macos/StreamAddress.swift -o "$work/test"
"$work/test"
