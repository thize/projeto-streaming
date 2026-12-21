import Foundation

// Pure-Swift Artemis-style performance stats overlay formatter (testable on macOS with swiftc).

enum OverlayHealth: Equatable {
    case good
    case warn
    case bad
}

struct StreamOverlayData: Equatable {
    let codec: String
    let width: Int
    let height: Int
    let rxFPS: Double
    let renderFPS: Double
    let fpsLimit: Int
    let bitrate: String
    let rttMs: String
    let decodeAvgMs: Double
    let superseded: Int
    let gpuErrors: Int
    let thermalState: Int
    let batteryPercent: Int?
}

enum StreamOverlayFormatter {
    static func thermalLabel(_ raw: Int) -> String {
        switch raw {
        case 0: return "normal"
        case 1: return "moderado"
        case 2: return "alto"
        case 3: return "crítico"
        default: return "—"
        }
    }

    static func videoLine(_ d: StreamOverlayData) -> String {
        let codec = d.codec.isEmpty ? "—" : d.codec
        let size = (d.width > 0 && d.height > 0) ? "\(d.width)×\(d.height)" : "aguardando"
        return "\(codec) · \(size) · VideoToolbox"
    }

    static func fpsLine(_ d: StreamOverlayData) -> String {
        let rx = d.rxFPS.isFinite && d.rxFPS >= 0 ? d.rxFPS : 0
        let rnd = d.renderFPS.isFinite && d.renderFPS >= 0 ? d.renderFPS : 0
        let base = String(format: "Rx %.1f · Render %.1f", rx, rnd)
        return d.fpsLimit > 0 ? "\(base) (lim. \(d.fpsLimit))" : base
    }

    static func bitrateLine(_ d: StreamOverlayData) -> String {
        let raw = d.bitrate.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !raw.isEmpty else { return "…" }
        if raw.hasSuffix(" kbps"),
           let kbps = Double(raw.dropLast(5).trimmingCharacters(in: .whitespaces)),
           kbps.isFinite, kbps >= 1000 {
            return String(format: "%.2f Mbps (%d kbps)", kbps / 1000.0, Int(kbps.rounded()))
        }
        return raw
    }

    static func latencyLine(_ d: StreamOverlayData) -> String {
        let rtt = d.rttMs.isEmpty ? "—" : "\(d.rttMs) ms"
        let dec = (d.decodeAvgMs.isFinite && d.decodeAvgMs > 0)
            ? String(format: "%.2f ms", d.decodeAvgMs)
            : "—"
        return "RTT \(rtt) · Decode \(dec)"
    }

    static func framesLine(_ d: StreamOverlayData) -> String {
        "Subst. \(max(0, d.superseded)) · Erros GPU \(max(0, d.gpuErrors))"
    }

    static func deviceLine(_ d: StreamOverlayData) -> String {
        var parts = ["Térmico \(thermalLabel(d.thermalState))"]
        if let pct = d.batteryPercent, (0...100).contains(pct) {
            parts.append("Bateria \(pct)%")
        }
        return parts.joined(separator: " · ")
    }

    static func health(_ d: StreamOverlayData) -> OverlayHealth {
        if d.gpuErrors > 0 || d.thermalState >= 3 { return .bad }
        if let rtt = Int(d.rttMs) {
            if rtt >= 80 { return .bad }
            if rtt >= 35 { return .warn }
        }
        if d.thermalState == 2 { return .warn }
        return .good
    }
}
