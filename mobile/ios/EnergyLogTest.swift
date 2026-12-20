import Foundation

@main enum EnergyLogTest {
    static func main() throws {
        var log = EnergyLog(economy:false)
        func sample(_ now: Double, _ frame: Int) {
            log.sample(now:now, frames:frame, battery:0.87, thermal:1, charging:false, brightness:0.65)
        }
        sample(25,40)
        sample(25.0001,42)
        sample(20,50)
        sample(30,1)
        sample(.nan,70)
        log.interrupt()
        sample(55.012,940)
        precondition(log.count == 2 && log.elapsedMS == 30012)
        precondition(log.csv.hasSuffix("ios,auto,0.000,0,87,1,0,0,65\nios,auto,30.012,900,87,1,0,1,65\n"))
        var other = EnergyLog(economy:true)
        other.sample(now:240, frames:1, battery:-1, thermal:8, charging:nil, brightness:.nan)
        precondition(other.csv.hasSuffix("ios,economy,0.000,0,,,,0,\n"))
        other.sample(now:270, frames:2, battery:1, thermal:3, charging:true, brightness:1)
        precondition(other.csv.hasSuffix("ios,economy,30.000,1,100,3,1,0,100\n"))
        precondition(log.frameCount == 900 && log.batteryDrop == 0 && log.gapCount == 0)
        precondition(log.averageFPS == 900000.0/30012 && log.sustainedFPS == nil)
        precondition(other.batteryDrop == nil)
        var trace = EnergyLog(economy:false)
        func record(_ second: Double, _ frames: Int, _ battery: Float, _ charging: Bool? = false) {
            trace.sample(now:second, frames:frames, battery:battery, thermal:0, charging:charging, brightness:0.5)
        }
        precondition(trace.averageFPS == nil && trace.batteryDrop == nil)
        for i in 0...60 { record(Double(i*30), 10+i*1800, 0.95) }
        precondition(trace.sustainedFPS == nil && trace.gapCount == 0 && !trace.stalled)
        record(1830, 108010+900, 0.91)
        precondition(trace.sustainedFPS == 30 && trace.batteryDrop == 4)
        record(1830.1,108910,0.91)
        precondition(!trace.stalled)
        record(1860,108910,0.92)
        precondition(trace.stalled && trace.batteryDrop == nil)
        record(1905,110260,0.90)
        precondition(trace.gapCount == 0 && trace.batteryDrop == nil)
        record(1950.001,111610,0.88)
        precondition(trace.gapCount == 1)
        for state: Bool? in [true, nil] {
            trace = EnergyLog(economy:true)
            record(0,10,0.92)
            record(30,910,0.91,state)
            record(60,1810,0.90)
            precondition(trace.batteryDrop == nil && trace.averageFPS == 30)
        }
        if let path = CommandLine.arguments.dropFirst().first {
            try log.csv.write(toFile:path, atomically:true, encoding:.utf8)
        }
        print("OK elapsed, relative frames, invalid and missing readings, charging, interruptions, profile isolation")
    }
}
