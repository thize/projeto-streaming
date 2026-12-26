import Foundation

// A cancellation racing with SecItemAdd must wait for its result. If the
// write won, the user still needs a local record they can explicitly forget.
final class Registration: @unchecked Sendable {
    private let lock = NSLock()
    private var open = true
    private var created = false

    func save(_ write: () -> Bool) -> Bool {
        lock.withLock {
            guard open else { return false }
            open = false
            created = write()
            return created
        }
    }

    var stored: Bool { lock.withLock { created } }

    func close() -> Bool {
        lock.withLock {
            open = false
            return created
        }
    }

    static func readable(_ data: Data) -> String? {
        guard let token = String(data:data, encoding:.utf8),
              token.utf8.count <= 4096,
              token.utf8.allSatisfy({ (33...126).contains($0) }) else { return nil }
        let parts = token.split(separator:".", omittingEmptySubsequences:false)
        guard parts.count == 2, !parts[0].isEmpty, parts[1].count == 43 else { return nil }
        for part in parts {
            let base64 = part.replacingOccurrences(of:"-",with:"+").replacingOccurrences(of:"_",with:"/")
            let padded = base64 + String(repeating:"=", count:(4 - base64.count % 4) % 4)
            guard let bytes = Data(base64Encoded:padded),
                  bytes.base64EncodedString().replacingOccurrences(of:"+",with:"-")
                    .replacingOccurrences(of:"/",with:"_").replacingOccurrences(of:"=",with:"") == part else { return nil }
        }
        return token
    }
}
