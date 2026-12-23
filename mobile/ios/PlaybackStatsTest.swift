import Foundation

@main struct PlaybackStatsTest {
    static func main() {
        var stats = PlaybackStats()
        precondition(stats.summary(at: 0) == "Aguardando vídeo")
        let a = stats.begin(1)!
        let rotation = stats.begin(1)!
        precondition(!stats.hasCapacity && stats.begin(2) == nil)
        stats.finish(rotation, success: true, now: 1)
        stats.finish(a, success: true, now: 1.1)
        stats.finish(a, success: false, now: 1.2)
        precondition(stats.frames == 1 && stats.completed == 2 && stats.errors == 0)
        let resize = stats.begin(1)!
        stats.finish(resize, success: true, now: 3)
        precondition(stats.frames == 1 && stats.summary(at: 3).contains("Sem quadro novo há 2 s"))
        let b = stats.begin(2)!
        let c = stats.begin(3)!
        stats.finish(c, success: true, now: 4)
        stats.finish(b, success: true, now: 4.1)
        let redraw = stats.begin(3)!
        stats.finish(redraw, success: true, now: 4.2)
        precondition(stats.frames == 3 && !stats.summary(at: 4.2).contains("Sem quadro"))
        let d = stats.begin(4)!
        let e = stats.begin(5)!
        stats.finish(d, success: false, now: 5)
        precondition(!stats.retryLast)
        stats.finish(e, success: false, now: 5.1)
        precondition(stats.retryLast && stats.frames == 3 && stats.errors == 2)
        let retry = stats.begin(5)!
        stats.finish(retry, success: true, now: 5.2)
        precondition(!stats.retryLast && stats.frames == 4 && stats.summary(at: 6).contains("Falhas no Metal: 2"))
        var longRun = PlaybackStats()
        for i in 0...1_728_000 {
            let ticket = longRun.begin(UInt64(i))!
            longRun.finish(ticket, success: true, now: Double(i)/60)
        }
        precondition(longRun.summary(at: 28800) == "Metal 60.0 fps · 08:00:00")
        func unit(_ nals: [[UInt8]]) -> Data { Data(nals.flatMap { [0, 0, 0, 1] + $0 }) }
        precondition(DecodeBacklog.isKeyframe(unit([[0x09, 0x10], [0x67, 1], [0x68, 1], [0x65, 0x88]])))
        precondition(DecodeBacklog.isKeyframe(unit([[0x46, 1], [0x40, 1], [0x42, 1], [0x26, 1]])))
        precondition(!DecodeBacklog.isKeyframe(unit([[0x09, 0x30], [0x41, 0x9a]])))
        precondition(!DecodeBacklog.isKeyframe(unit([[0x46, 1], [0x02, 1]])))
        var backlog = DecodeBacklog()
        for _ in 0..<DecodeBacklog.limit { precondition(backlog.admit(keyframe: false)) }
        precondition(!backlog.admit(keyframe: true))
        backlog.done()
        precondition(!backlog.admit(keyframe: false))
        precondition(backlog.admit(keyframe: true))
        backlog.done()
        precondition(backlog.admit(keyframe: false))
        // One request per run of drops, and another if the keyframe came while there was no room.
        var full = DecodeBacklog()
        for _ in 0..<DecodeBacklog.limit { precondition(full.admit(keyframe: false) && !full.takeRequest()) }
        precondition(!full.admit(keyframe: false) && full.takeRequest())
        precondition(!full.admit(keyframe: false) && !full.takeRequest())
        precondition(!full.admit(keyframe: true) && !full.takeRequest())
        full.done()
        precondition(!full.admit(keyframe: false) && full.takeRequest())
        precondition(!full.admit(keyframe: false) && !full.takeRequest())
        precondition(full.admit(keyframe: true) && !full.takeRequest())
        var failure = DecodeFailure()
        precondition(failure.failed(keyframe: false))
        precondition(!failure.failed(keyframe: false))
        precondition(failure.failed(keyframe: true))
        failure.decoded()
        precondition(failure.failed(keyframe: false))
        backlog.close()
        backlog.done()
        precondition(!backlog.admit(keyframe: true))
        print("OK rotations, two in flight, duplicate and reordered completions, failures, retry, stall and simulated 8 h")
    }
}
