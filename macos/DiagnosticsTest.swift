import Cocoa

@main struct DiagnosticsTest {
    static func main() throws {
        _ = NSApplication.shared
        let exe = URL(fileURLWithPath: "target/Stream.app/Contents/MacOS/stream")
        let data = try NetworkReport.run(tool: exe)
        let report = try JSONDecoder().decode(NetworkReport.self,from:data)
        precondition(report.samples.count == 20)
        var payload = try JSONSerialization.jsonObject(with: data) as! [String:Any]
        var samples = payload["samples"] as! [[String:Any]]
        samples[0]["name"] = "private"
        payload["samples"] = samples
        payload["ip"] = "192.0.2.17"
        let sanitized = try NetworkReport.filtered(JSONSerialization.data(withJSONObject: payload))
        precondition(data == sanitized)
        for (key,value) in [("schema",2 as Any),("os","private"),("samples",[]),("executable_sha256",[1])] {
            var bad = payload
            bad[key] = value
            let encoded = try JSONSerialization.data(withJSONObject: bad)
            precondition((try? NetworkReport.filtered(encoded)) == nil)
        }
        let panel = Diagnostics()
        let button = panel.button
        precondition(button.target === panel && button.action != nil)
        precondition(button.fittingSize.width <= button.frame.width)
        precondition(!button.frame.intersects(NSMakeRect(24,517,274,32)))
        let alert = panel.preview(data)
        let preview = (alert.accessoryView as! NSScrollView).documentView as! NSTextView
        precondition(!preview.isEditable && preview.isSelectable && preview.string == String(decoding:data,as:UTF8.self))
        precondition(alert.buttons.count == 2)
        print("OK packaged diagnostic, 20 scenarios, filtered export, invalid reports and preview")
    }
}
