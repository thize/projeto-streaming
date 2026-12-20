import Foundation

enum AccessForm {
    static let passwordHint = "Use de 12 a 128 letras sem acentos, números ou símbolos ASCII, sem espaços."
    static func code(_ raw: String, guest: Bool) -> String? {
        if guest {
            guard (12...128).contains(raw.utf8.count),raw.utf8.allSatisfy({ (33...126).contains($0) }) else { return nil }
            return "pw:" + raw
        }
        var invitation = raw.trimmingCharacters(in:.whitespacesAndNewlines)
        if invitation.hasPrefix("pairing ") { invitation.removeFirst(8) }
        guard !invitation.hasPrefix("pw:"),invitation.utf8.count < 4096,
              invitation.utf8.allSatisfy({ (33...126).contains($0) }) else { return nil }
        return invitation
    }
}
