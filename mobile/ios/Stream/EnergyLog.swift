import Foundation

/// Session-relative samples only. No device identifier, host, wall clock or media.
struct EnergyLog {
    let economy: Bool
    private(set) var csv = "platform,profile,elapsed_s,frames,battery_pct,thermal,charging,interruptions,brightness_pct\n"
    private(set) var count = 0
    private(set) var interruptions = 0
    private(set) var elapsedMS = 0
    private var origin: TimeInterval?
    private var initialFrames = 0
    private var lastFrames = 0
    private var warm: (ms: Int, frames: Int)?
    private var firstBattery: Int?
    private var previousBattery: Int?
    private var comparablePower = true
    private var lastProgressMS = 0
    private(set) var gapCount = 0
    private(set) var stalled = false

    var frameCount: Int { lastFrames - initialFrames }
    var averageFPS: Double? {
        elapsedMS > 0 ? Double(frameCount) * 1000 / Double(elapsedMS) : nil
    }
    var sustainedFPS: Double? {
        guard let warm, elapsedMS > warm.ms else { return nil }
        return Double(lastFrames - warm.frames) * 1000 / Double(elapsedMS - warm.ms)
    }
    var batteryDrop: Int? {
        guard comparablePower, count >= 2, let firstBattery, let previousBattery else { return nil }
        return firstBattery - previousBattery
    }

    init(economy: Bool) { self.economy = economy }
    mutating func interrupt() { interruptions += 1 }

    mutating func sample(now: TimeInterval, frames: Int, battery: Float?, thermal: Int,
                         charging: Bool?, brightness: Double) {
        guard now.isFinite, now >= 0, frames >= lastFrames else { return }
        if origin == nil {
            origin = now
            initialFrames = frames
        }
        let delta = ((now - (origin ?? now)) * 1000).rounded()
        guard delta >= 0, delta < Double(Int.max), count == 0 || delta > Double(elapsedMS) else { return }
        if Int(delta) - elapsedMS > 45000 { gapCount += 1 }
        elapsedMS = Int(delta)
        if count == 0 || frames != lastFrames { lastProgressMS = elapsedMS }
        if elapsedMS - lastProgressMS >= 30000 { stalled = true }
        if elapsedMS >= 1800000 && warm == nil { warm = (elapsedMS, frames) }
        lastFrames = frames
        let time = String(elapsedMS / 1000) + "." + String(format:"%03d",elapsedMS % 1000)
        let level = battery.flatMap { (0...1).contains($0) ? String(Int(($0*100).rounded())) : nil } ?? ""
        if let percent = Int(level), charging == false {
            if let previousBattery, percent > previousBattery { comparablePower = false }
            if count == 0 { firstBattery = percent }
            previousBattery = percent
        } else {
            comparablePower = false
        }
        let light = (0...1).contains(brightness) ? String(Int((brightness*100).rounded())) : ""
        let state = (0...3).contains(thermal) ? String(thermal) : ""
        let power = charging.map { $0 ? "1" : "0" } ?? ""
        let row = ["ios", economy ? "economy" : "auto", time, String(frames-initialFrames),
                   level, state, power, String(interruptions), light]
        csv += row.joined(separator:",") + "\n"
        count += 1
    }
}
