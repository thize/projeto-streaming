#!/bin/sh
# Drive the panel with the actual CLI protocol, without starting a service.
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cat macos/Host.swift > "$work/Host.swift"
cat >> "$work/Host.swift" <<'SWIFT'
extension HostPanel {
    func testAdaptation() {
        let titles = quality.itemTitles, idle = state.frame
        let down = "quality 9600 perda ou fila persistente"
        let up = "quality 10800 seis amostras estáveis"
        event(down)
        precondition(adjustment.isHidden && sessionTarget == nil)
        event("streaming-desktop fd12:abcd:abcd:abcd:abcd:abcd:abcd:abcd")
        let status = state.stringValue
        event(down)
        precondition(!adjustment.isHidden && adjustment.stringValue.contains("12000 → 9600 kbps"))
        precondition(adjustment.stringValue.contains("perda de pacotes"))
        precondition(quality.indexOfSelectedItem == 0 && state.stringValue == status)
        for label in [caption,state,adjustment] {
            let required = label.cell!.cellSize(forBounds:NSRect(x:0,y:0,width:label.frame.width,height:500))
            precondition(required.height <= label.frame.height)
        }
        precondition(!adjustment.frame.intersects(state.frame) && !caption.frame.intersects(state.frame))
        event("extras 0 443")
        event("audio-unavailable")
        let warning = state.stringValue
        event(up)
        precondition(state.stringValue == warning && adjustment.stringValue.contains("9600 → 10800"))
        precondition(adjustment.stringValue.contains("seis amostras estáveis"))
        let previous = adjustment.stringValue
        for invalid in ["quality","quality x causa","quality 9000 causa","quality 499 perda ou fila persistente",
                        "quality 12001 seis amostras estáveis","quality 9600 seis amostras estáveis",up] {
            event(invalid)
            precondition(adjustment.stringValue == previous && sessionTarget == 10800)
        }
        event("request 127.0.0.1 003456")
        event(down)
        precondition(adjustment.isHidden && code.stringValue == "003456" && state.frame == idle)
        event("viewing 127.0.0.1")
        event(down)
        precondition(adjustment.stringValue.contains("12000 → 9600"))
        event("capture-failed")
        precondition(adjustment.isHidden && sessionTarget == nil)
        access.selectItem(at:1)
        event("guest-active")
        event(down)
        precondition(!adjustment.isHidden && state.stringValue.contains("Visitante"))
        event("guest")
        precondition(adjustment.isHidden && sessionTarget == nil)
        access.selectItem(at:0)
        for index in 1..<quality.numberOfItems {
            quality.selectItem(at:index)
            event("viewing 127.0.0.1")
            event(down)
            precondition(adjustment.isHidden && quality.indexOfSelectedItem == index)
        }
        quality.selectItem(at:0)
        event("viewing 127.0.0.1")
        event(down)
        stop()
        precondition(sessionTarget == nil && adjustment.isHidden && adjustment.stringValue.isEmpty)
        precondition(titles == quality.itemTitles && quality.indexOfSelectedItem == 0)
        print("OK adaptive targets, causes, layout, stale messages, fixed profiles, guests and session reset")
    }
}
@main struct AdaptivePanelTest {
    static func main() {
        _ = NSApplication.shared
        HostPanel().testAdaptation()
    }
}
SWIFT
swiftc "$work/Host.swift" macos/Room.swift macos/StreamAddress.swift -o "$work/test"
"$work/test"
