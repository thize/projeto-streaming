import Foundation

enum AccessForm {
    static let passwordHint = "A senha tem de 4 a 128 caracteres, sem espaços nas pontas."
    // Same rule as `valid_host_password`. The core finds out whether the computer registers this
    // device ("hp:") or only lets it watch, which asks for the longer viewing password ("pw:").
    static func code(_ raw: String, password: Bool) -> String? {
        if password {
            guard (4...128).contains(raw.utf8.count), raw.utf8.allSatisfy({ $0 >= 32 && $0 != 127 }),
                  raw == raw.trimmingCharacters(in:.whitespacesAndNewlines) else { return nil }
            return "hp:" + raw
        }
        var invitation = raw.trimmingCharacters(in:.whitespacesAndNewlines)
        if invitation.hasPrefix("pairing ") { invitation.removeFirst(8) }
        guard !isPassword(invitation),invitation.utf8.count < 4096,
              invitation.utf8.allSatisfy({ (33...126).contains($0) }) else { return nil }
        return invitation
    }
    static func isPassword(_ token: String) -> Bool { token.hasPrefix("pw:") || token.hasPrefix("hp:") }
}
