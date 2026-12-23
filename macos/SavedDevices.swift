import Foundation

struct SavedDevice: Codable, Equatable {
    var address: String
    var endpoint: String
    var name: String
    var fingerprint: String?
    var manualRecord: String?
    var favorite: Bool
    var lastConnected: TimeInterval
    // Network card of the computer, sent by it inside a session.
    var mac: String? = nil

    var title: String { name.isEmpty ? address : name }

    var vaultIds: [String] {
        var ids = [String]()
        if let fp = fingerprint, fp.count == 64 {
            ids.append("lan-" + String(fp.prefix(40)))
        }
        if let rec = manualRecord, !rec.isEmpty, !ids.contains(rec) {
            ids.append(rec)
        }
        return ids
    }
}

// Persists paired computers permanently across restarts (Moonlight/Artemis model).
// Never stores secrets, invitations, or guest passwords; credentials stay in Keychain.
final class SavedDeviceStore {
    static let maxDevices = 32
    private let defaults: UserDefaults
    private let key: String
    private(set) var devices: [SavedDevice] = []

    init(defaults: UserDefaults = .standard, key: String = "local.stream.savedDevices.v1") {
        self.defaults = defaults
        self.key = key
        load()
    }

    static func sanitizeName(_ raw: String) -> String {
        let filtered = raw.unicodeScalars.filter {
            !CharacterSet.controlCharacters.contains($0) &&
            !CharacterSet.newlines.contains($0) &&
            $0.properties.generalCategory != .format
        }
        return String(String(filtered).trimmingCharacters(in: .whitespaces).prefix(48))
    }

    private static func validFingerprint(_ raw: String?) -> String? {
        guard let raw, raw.utf8.count == 64, raw.allSatisfy({ $0.isHexDigit }) else { return nil }
        return raw.lowercased()
    }

    private func load() {
        guard let data = defaults.data(forKey: key),
              let decoded = try? JSONDecoder().decode([SavedDevice].self, from: data) else {
            devices = []
            return
        }
        var unique = [SavedDevice]()
        var seen = Set<String>()
        for var item in decoded {
            guard let parsed = StreamAddress(item.address), seen.insert(parsed.endpoint).inserted else { continue }
            item.address = item.address.trimmingCharacters(in: .whitespacesAndNewlines)
            item.endpoint = parsed.endpoint
            item.name = Self.sanitizeName(item.name)
            item.fingerprint = Self.validFingerprint(item.fingerprint)
            unique.append(item)
            if unique.count >= Self.maxDevices { break }
        }
        devices = unique
        sortDevices()
    }

    private func sortDevices() {
        devices.sort { a, b in
            if a.favorite != b.favorite { return a.favorite }
            if a.lastConnected != b.lastConnected { return a.lastConnected > b.lastConnected }
            return a.title.localizedCaseInsensitiveCompare(b.title) == .orderedAscending
        }
    }

    private func persist() {
        if devices.isEmpty {
            defaults.removeObject(forKey: key)
        } else if let data = try? JSONEncoder().encode(devices) {
            defaults.set(data, forKey: key)
        }
    }

    @discardableResult
    func remember(address: String, fingerprint: String? = nil, manualRecord: String? = nil,
                  now: TimeInterval = Date().timeIntervalSince1970) -> SavedDevice? {
        let trimmed = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parsed = StreamAddress(trimmed) else { return nil }
        let fp = Self.validFingerprint(fingerprint)
        let rec = (manualRecord?.isEmpty == false) ? manualRecord : nil

        if let idx = devices.firstIndex(where: { item in
            (fp != nil && item.fingerprint == fp) || item.endpoint == parsed.endpoint
        }) {
            var updated = devices[idx]
            updated.address = trimmed
            updated.endpoint = parsed.endpoint
            if let fp { updated.fingerprint = fp }
            if let rec { updated.manualRecord = rec }
            updated.lastConnected = now
            devices[idx] = updated
            // Remove any duplicate endpoint created if the host's IP moved onto another entry.
            devices = devices.enumerated().filter { $0.offset == idx || $0.element.endpoint != parsed.endpoint }.map(\.element)
            sortDevices()
            persist()
            return updated
        }

        let created = SavedDevice(
            address: trimmed,
            endpoint: parsed.endpoint,
            name: "",
            fingerprint: fp,
            manualRecord: rec,
            favorite: false,
            lastConnected: now
        )
        devices.append(created)
        sortDevices()
        if devices.count > Self.maxDevices {
            if let dropIndex = devices.lastIndex(where: { !$0.favorite }) {
                devices.remove(at: dropIndex)
            } else {
                devices.removeLast()
            }
        }
        persist()
        return created
    }

    func rename(endpoint: String, name: String) {
        guard let idx = devices.firstIndex(where: { $0.endpoint == endpoint }) else { return }
        devices[idx].name = Self.sanitizeName(name)
        sortDevices()
        persist()
    }

    func learnCard(endpoint: String, mac: String) {
        guard let idx = devices.firstIndex(where: { $0.endpoint == endpoint }), devices[idx].mac != mac else { return }
        devices[idx].mac = mac
        persist()
    }

    func toggleFavorite(endpoint: String) {
        guard let idx = devices.firstIndex(where: { $0.endpoint == endpoint }) else { return }
        devices[idx].favorite.toggle()
        sortDevices()
        persist()
    }

    @discardableResult
    func forget(endpoint: String) -> SavedDevice? {
        guard let idx = devices.firstIndex(where: { $0.endpoint == endpoint }) else { return nil }
        let removed = devices.remove(at: idx)
        persist()
        return removed
    }

    func device(forAddress raw: String) -> SavedDevice? {
        guard let parsed = StreamAddress(raw.trimmingCharacters(in: .whitespacesAndNewlines)) else { return nil }
        return devices.first { $0.endpoint == parsed.endpoint }
    }

    func mergedAddresses(nearby: [String]) -> [String] {
        var result = [String]()
        var seen = Set<String>()
        for dev in devices {
            if seen.insert(dev.endpoint).inserted {
                result.append(dev.address)
            }
        }
        for raw in nearby {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard let parsed = StreamAddress(trimmed) else { continue }
            if seen.insert(parsed.endpoint).inserted {
                result.append(trimmed)
            }
        }
        return result
    }
}
