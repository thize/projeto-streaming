import Foundation

// This small, versioned format only carries playback and input preferences.
struct Preferences: Equatable {
    let audio: Bool
    let absolute: Bool
    let order: String

    var code: String { "STREAM1-\(audio ? 1 : 0)\(absolute ? 1 : 0)-\(order)" }

    static func parse(_ value: String) -> Preferences? {
        guard value.utf8.count == 18 else { return nil }
        let parts = value.split(separator:"-", omittingEmptySubsequences:false)
        guard parts.count == 3, parts[0] == "STREAM1",
              parts[1].count == 2, parts[1].allSatisfy({ $0 == "0" || $0 == "1" }),
              parts[2].sorted() == Array("0123456") else { return nil }
        return Preferences(audio: parts[1].first == "1", absolute: parts[1].last == "1", order:String(parts[2]))
    }
}

// The picture asked of a registered computer for the next session. Guests do not choose.
struct Picture: Equatable {
    var resolution = "auto"
    var fps = 60
    var mbps = 0

    static func stored(_ defaults: UserDefaults) -> Picture {
        var value = Picture()
        value.resolution = defaults.string(forKey: "videoResolution") ?? value.resolution
        if defaults.object(forKey: "videoFps") != nil { value.fps = defaults.integer(forKey: "videoFps") }
        value.mbps = defaults.integer(forKey: "videoMbps")
        return value
    }

    // The arguments of stream_profile: size 0 is the computer's own, kbps 0 is automatic.
    func request(economy: Bool, screenFPS: Int) -> PictureRequest {
        let size: (UInt16, UInt16)
        switch resolution {
        case "computer": size = (0, 0)
        case "hd": size = (1280, 720)
        default: size = (1920, 1080)
        }
        let rate = economy || fps == 30 ? 30 : fps == 120 && screenFPS >= 120 ? 120 : 60
        let kbps = [5, 10, 20, 40].contains(mbps) ? mbps * 1000 : 0
        return PictureRequest(width: size.0, height: size.1, fps: UInt16(rate), kbps: UInt32(kbps))
    }
}

struct PictureRequest: Equatable {
    let width: UInt16
    let height: UInt16
    let fps: UInt16
    let kbps: UInt32
}

// The decoder still processes reference frames. This only caps Metal refreshes.
enum DisplayBudget {
    static func fps(economy: Bool, lowPower: Bool, thermal: Int, chosen: Int = 60) -> Int {
        if thermal >= 3 { return 15 }
        return economy || lowPower || thermal >= 2 ? 30 : chosen >= 120 ? 120 : 60
    }
}
