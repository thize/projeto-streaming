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

// The decoder still processes reference frames. This only caps Metal refreshes.
enum DisplayBudget {
    static func fps(economy: Bool, lowPower: Bool, thermal: Int) -> Int {
        if thermal >= 3 { return 15 }
        return economy || lowPower || thermal >= 2 ? 30 : 60
    }
}
