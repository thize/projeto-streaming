#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
id="local.stream.fixture.$(uuidgen)"
app="$work/Fixture.app"
mkdir -p "$app/Contents/MacOS"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$id</string>
<key>CFBundleName</key><string>Fixture</string>
<key>CFBundleExecutable</key><string>Fixture</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSUIElement</key><true/>
</dict></plist>
EOF
cat > "$work/Fixture.swift" <<'EOF'
import Cocoa
final class Delegate: NSObject, NSApplicationDelegate {
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        DispatchQueue.main.asyncAfter(deadline:.now()+0.5) { sender.reply(toApplicationShouldTerminate:true) }
        return .terminateLater
    }
}
let delegate = Delegate()
let app = NSApplication.shared
app.delegate = delegate
DispatchQueue.main.asyncAfter(deadline:.now()+40) { app.terminate(nil) }
app.run()
EOF
swiftc "$work/Fixture.swift" -o "$app/Contents/MacOS/Fixture"
codesign --force --sign - "$app"
# Swift private members are visible to extensions in the same file.
# Only this temporary compilation unit includes the test driver.
cat macos/Host.swift > "$work/Host.swift"
# Exercise renewal between dispatch and the real workspace callback. Only the
# temporary test driver supplies consent. No product code is rewritten.
python3 - >> "$work/Host.swift" <<'PYTEST'
from pathlib import Path
driver = Path("macos/LibraryTest.swift").read_text()
def insert(before, extra):
    global driver
    assert driver.count(before) == 1
    driver = driver.replace(before, extra + before)
insert('        try action(0,confirmed:false)', """
        try action(0,confirmed:true)
        // Revoke before returning to the main loop, then negotiate a different client.
        event("extras 0 200")
        guard apps.nonce == nil, appTimer == nil, opening != nil else { throw TestFailure("revocation") }
        event("extras 16 202")
        guard try JSONDecoder().decode([String].self,from:frame("202")) == ["Fixture.app"] else {
            throw TestFailure("renewal names")
        }
        let initial = try JSONDecoder().decode(AppState.self,from:frame("202"))
        guard initial.owned.isEmpty else { throw TestFailure("premature ownership") }
        event("extra 16 AA==")
        let busy = try JSONDecoder().decode(AppState.self,from:frame("202"))
        guard busy.result == "busy" else { throw TestFailure("second launch accepted") }
        event("extras 0 203")
        try wait("late launch") { fixtures().first?.isFinishedLaunching == true && self.opening == nil }
        guard apps.owned.isEmpty else { throw TestFailure("late callback granted ownership") }
        try begin("201",owned:[])
        event("extra 16 IA==")
        try state("unavailable",[])
        guard let late = fixtures().first, late.terminate() else { throw TestFailure("late fixture") }
        try wait("late fixture exit") { late.isTerminated && self.runningApps().isEmpty }
        reportApps()
        try state("state",[],[])
""")
insert('        try action(32,confirmed:false)', """
        let stale = apps.request(32,count:1,running:runningApps())!
        try begin("103",owned:[0])
        try begin("102",owned:[0])
        performApp(stale,confirmed:true)
        guard closing == nil, !opened.isTerminated else { throw TestFailure("reused confirmation") }
""")
insert('        try wait("normal termination")', """
        try begin("104",owned:[0])
        guard closing != nil else { throw TestFailure("forgot in-flight close") }
        event("extra 16 IA==")
        try state("busy",[0])
""")
driver = driver.replace('try state("closed",[],[])','''try state("state",[],[])
        guard closing == nil && apps.owned.isEmpty else { throw TestFailure("stale close state") }
        try action(0,confirmed:true)
        try wait("fresh launch") { self.opening == nil }
        try state("opened",[0])
        try wait("fresh ready") { fixtures().first?.isFinishedLaunching == true }
        try action(32,confirmed:true)
        try state("closing",[0])
        try wait("fresh close") { self.runningApps().isEmpty }
        reportApps()
        try state("closed",[],[])
        print("OK revocation, stale callbacks, nonce reuse, pending close and renewal")''')
print(driver)
PYTEST
swiftc "$work/Host.swift" macos/Theme.swift macos/StreamAddress.swift -o "$work/test"
"$work/test" "$app" "$id"
