// An encoder target is distinct from the measured video throughput.
// Values belong only to the current session and never update a saved profile.
struct SessionBitrate: Equatable {
    let kbps: Int
    let reason: String

    init?(_ event: String) {
        let parts = event.split(separator: " ", omittingEmptySubsequences: false)
        guard parts.count == 2, (3...6).contains(parts[0].count),
              parts[0].utf8.allSatisfy({ (48...57).contains($0) }),
              let value = Int(parts[0]), (500...100000).contains(value) else { return nil }
        kbps = value
        switch parts[1] {
        case "initial": reason = "Meta inicial do computador"
        case "congestion": reason = "Redução por perdas ou fila persistente"
        case "stable": reason = "Aumento após seis amostras estáveis"
        default: return nil
        }
    }

    var description: String { "Meta de vídeo · \(kbps) kbps · \(reason)" }
}
