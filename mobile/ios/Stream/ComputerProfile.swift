import Foundation

struct ComputerProfile: Codable, Equatable, Identifiable {
    let ip: String
    var name = ""
    var audio: Bool?
    var absolute: Bool?
    var mac = ""
    var id: String { ip }
    var title: String { name.isEmpty ? ip : name }

    enum CodingKeys: String, CodingKey { case ip, name, audio, absolute, mac }

    init(ip: String, name: String = "", audio: Bool? = nil, absolute: Bool? = nil, mac: String = "") {
        self.ip = ip
        self.name = name
        self.audio = audio
        self.absolute = absolute
        self.mac = mac
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        ip = try c.decode(String.self, forKey: .ip)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
        audio = try c.decodeIfPresent(Bool.self, forKey: .audio)
        absolute = try c.decodeIfPresent(Bool.self, forKey: .absolute)
        mac = try c.decodeIfPresent(String.self, forKey: .mac) ?? ""
    }

    var normalized: Self {
        var copy = self
        let safe = name.unicodeScalars.filter {
            !CharacterSet.controlCharacters.contains($0) &&
            !CharacterSet.newlines.contains($0) && $0.properties.generalCategory != .format
        }
        copy.name = String(String(safe).trimmingCharacters(in: .whitespaces).prefix(48))
        let safeMac = mac.unicodeScalars.filter {
            CharacterSet(charactersIn: "0123456789abcdefABCDEF:-").contains($0)
        }
        copy.mac = String(String(safeMac).prefix(17))
        return copy
    }
}

// Per-computer overrides never carry invitations or grants for a future session.
struct ComputerProfiles {
    private let defaults: UserDefaults
    private let key: String
    private(set) var entries: [String:ComputerProfile]

    init(_ defaults: UserDefaults = .standard) {
        self.defaults = defaults
        let base = "local.stream.computers.v1"
        #if DEBUG && targetEnvironment(simulator)
        let env = ProcessInfo.processInfo.environment
        if env["STREAM_UI_OFFLINE"] == "1", let id = UUID(uuidString: env["STREAM_TEST_PROFILES"] ?? "") {
            key = base + ".test." + id.uuidString
        } else { key = base }
        #else
        key = base
        #endif
        if let data = defaults.data(forKey: key),
           let decoded = try? JSONDecoder().decode([String:ComputerProfile].self,from:data) {
            entries = decoded.filter { $0.key == $0.value.ip }.mapValues { $0.normalized }
        } else { entries = [:] }
    }

    subscript(_ ip: String) -> ComputerProfile { entries[ip] ?? ComputerProfile(ip:ip) }

    mutating func save(_ profile: ComputerProfile) {
        let value = profile.normalized
        if value == ComputerProfile(ip:value.ip) {
            entries.removeValue(forKey:value.ip)
        } else { entries[value.ip] = value }
        if entries.isEmpty { defaults.removeObject(forKey:key) }
        else if let data = try? JSONEncoder().encode(entries) { defaults.set(data,forKey:key) }
    }
}
