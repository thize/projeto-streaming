import Foundation

@main enum StreamOverlayTest {
    static func main() {
        var stats = PlaybackStats()
        stats.recordDecoded(at: 10.0, decodeMs: 1.5, supersededPrevious: false)
        stats.recordDecoded(at: 10.5, decodeMs: 2.5, supersededPrevious: true)
        stats.recordDecoded(at: 11.0, decodeMs: 2.0, supersededPrevious: false)
        let t1 = stats.begin(1)!
        stats.finish(t1, success: true, now: 10.0)
        let t2 = stats.begin(2)!
        stats.finish(t2, success: true, now: 11.0)
        let snap = stats.overlay(at: 11.1)
        precondition(snap.decoded == 3 && snap.superseded == 1 && snap.rendered == 2 && snap.gpuErrors == 0)
        precondition(abs(snap.rxFPS - 2.0) < 0.01)
        precondition(abs(snap.renderFPS - 1.0) < 0.01)
        precondition(snap.decodeAvgMs > 1.5 && snap.decodeAvgMs < 2.1)

        let data = StreamOverlayData(
            codec: "HEVC",
            width: 1920,
            height: 1080,
            rxFPS: 60.0,
            renderFPS: 59.8,
            fpsLimit: 30,
            bitrate: "5600 kbps",
            rttMs: "14",
            decodeAvgMs: 1.42,
            superseded: 2,
            gpuErrors: 0,
            thermalState: 0,
            batteryPercent: 84
        )
        precondition(StreamOverlayFormatter.videoLine(data) == "HEVC · 1920×1080 · VideoToolbox")
        precondition(StreamOverlayFormatter.fpsLine(data) == "Rx 60.0 · Render 59.8 (lim. 30)")
        precondition(StreamOverlayFormatter.bitrateLine(data) == "5.60 Mbps (5600 kbps)")
        precondition(StreamOverlayFormatter.latencyLine(data) == "RTT 14 ms · Decode 1.42 ms")
        precondition(StreamOverlayFormatter.framesLine(data) == "Subst. 2 · Erros GPU 0")
        precondition(StreamOverlayFormatter.deviceLine(data) == "Térmico normal · Bateria 84%")
        precondition(StreamOverlayFormatter.health(data) == .good)

        let warnData = StreamOverlayData(
            codec: "", width: 0, height: 0, rxFPS: .nan, renderFPS: -1, fpsLimit: 0,
            bitrate: "850 kbps", rttMs: "45", decodeAvgMs: .nan, superseded: 0, gpuErrors: 0,
            thermalState: 2, batteryPercent: nil
        )
        precondition(StreamOverlayFormatter.videoLine(warnData) == "— · aguardando · VideoToolbox")
        precondition(StreamOverlayFormatter.fpsLine(warnData) == "Rx 0.0 · Render 0.0")
        precondition(StreamOverlayFormatter.bitrateLine(warnData) == "850 kbps")
        precondition(StreamOverlayFormatter.latencyLine(warnData) == "RTT 45 ms · Decode —")
        precondition(StreamOverlayFormatter.deviceLine(warnData) == "Térmico alto")
        precondition(StreamOverlayFormatter.health(warnData) == .warn)

        let badData = StreamOverlayData(
            codec: "H.264", width: 1280, height: 720, rxFPS: 30, renderFPS: 29, fpsLimit: 60,
            bitrate: "", rttMs: "95", decodeAvgMs: 5, superseded: 0, gpuErrors: 1,
            thermalState: 3, batteryPercent: 12
        )
        precondition(StreamOverlayFormatter.bitrateLine(badData) == "…")
        precondition(StreamOverlayFormatter.health(badData) == .bad)

        print("OK Artemis iOS overlay metrics, EMA decode, FPS window, bitrate Mbps and health colors")
    }
}
