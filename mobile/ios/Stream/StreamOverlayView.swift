import SwiftUI

// Floating click-through Artemis-style performance HUD rendered directly over the video stream.
struct StreamOverlayView: View {
    let player: Player
    let codec: String
    let dimensions: CGSize
    let bitrate: String
    let sound: String
    let rtt: String
    let fpsLimit: Int
    let thermal: Int
    let videoTarget: SessionBitrate?
    @ObservedObject var measurement: EnergyRecording

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { _ in
            let metrics = player.overlayMetrics
            let level = UIDevice.current.batteryLevel
            let batteryPct: Int? = level < 0 ? nil : Int((level * 100).rounded())
            let data = StreamOverlayData(
                codec: codec,
                width: Int(dimensions.width),
                height: Int(dimensions.height),
                rxFPS: metrics.rxFPS,
                renderFPS: metrics.renderFPS,
                fpsLimit: fpsLimit,
                bitrate: bitrate,
                rttMs: rtt,
                decodeAvgMs: metrics.decodeAvgMs,
                superseded: metrics.superseded,
                gpuErrors: metrics.gpuErrors,
                thermalState: thermal,
                batteryPercent: batteryPct
            )
            let accent = color(for: StreamOverlayFormatter.health(data))
            let batteryText = batteryPct.map { " · Bateria \($0)%" } ?? ""
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Circle().fill(accent).frame(width: 7, height: 7)
                    Text("STREAM · OVERLAY")
                        .font(.system(size: 10, weight: .bold, design: .monospaced))
                        .foregroundStyle(accent)
                }
                row("Vídeo", StreamOverlayFormatter.videoLine(data))
                row("FPS", StreamOverlayFormatter.fpsLine(data))
                row("Taxa", StreamOverlayFormatter.bitrateLine(data))
                row("Latência", StreamOverlayFormatter.latencyLine(data))
                if !sound.isEmpty { row("Som", sound) }
                row("Quadros", StreamOverlayFormatter.framesLine(data))
                row("Aparelho", StreamOverlayFormatter.deviceLine(data))
                if let target = videoTarget {
                    Text(target.description)
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(.white.opacity(0.82))
                        .accessibilityIdentifier("session.target")
                }
                Text(player.playbackSummary + batteryText + (measurement.recording ? " · Medindo autonomia" : ""))
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.75))
                    .accessibilityIdentifier("session.rate")
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .background(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(Color.black.opacity(0.74))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(accent.opacity(0.35), lineWidth: 1)
                    )
            )
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("session.overlay")
        }
        .allowsHitTesting(false)
        .onAppear { measurement.metricsVisible(true) }
        .onDisappear { measurement.metricsVisible(false) }
    }

    private func row(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(label)
                .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                .foregroundStyle(.white.opacity(0.62))
                .frame(width: 56, alignment: .leading)
            Text(value)
                .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                .foregroundStyle(.white.opacity(0.95))
                .lineLimit(2)
        }
    }

    private func color(for health: OverlayHealth) -> Color {
        switch health {
        case .good: return Color(red: 0.51, green: 0.91, blue: 0.75)
        case .warn: return Color(red: 1.0, green: 0.80, blue: 0.36)
        case .bad: return Color(red: 1.0, green: 0.45, blue: 0.42)
        }
    }
}
