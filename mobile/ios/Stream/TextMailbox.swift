import Foundation

/// One negotiated session, one pending message. An identical repeat still needs a new review.
struct TextMailbox {
    struct Access: Identifiable, Equatable { let id = UUID() }
    struct Message: Identifiable, Equatable {
        let id = UUID()
        let body: String
    }
    static let limit = 16384
    private(set) var access: Access?
    private(set) var pending: Message?
    private(set) var refused = false
    private(set) var disabled = false

    static func valid(_ body: String) -> Bool {
        (1...limit).contains(body.utf8.count) && !body.utf8.contains(0)
    }
    mutating func authorize(_ allowed: Bool) {
        guard !disabled else { return }
        access = allowed ? Access() : nil
        refused = !allowed
        pending = nil
    }
    mutating func suspend() {
        pending = nil
        if access != nil { access = Access() }
    }
    mutating func disable() {
        self = TextMailbox()
        disabled = true
    }
    mutating func receive(_ body: String) {
        guard access != nil, Self.valid(body) else { return }
        pending = Message(body: body)
    }
    mutating func take(_ id: UUID, for opened: Access) -> String? {
        guard opened == access, let pending, pending.id == id else { return nil }
        self.pending = nil
        return pending.body
    }
}
