import Foundation

// Quick profile that comes with the app. What is in `fixed` cannot be changed while it is in use;
// every other setting stays as the person left it.
struct ReadyProfile {
    let id: String
    let title: String
    let symbol: String
    let detail: String
    let fixed: [String: Any]

    static let all = [
        ReadyProfile(id: "auto", title: "Automático", symbol: "wand.and.stars",
                     detail: "Texto nítido; o mouse troca sozinho nos jogos",
                     fixed: ["client.sessionMode": "desktop", "client.yuv444": true, "client.pointerMode": "auto",
                             "client.vsync": false, "client.codec": "auto"]),
        ReadyProfile(id: "desktop", title: "Trabalho / Desktop", symbol: "desktopcomputer",
                     detail: "Texto nítido e mouse de desktop",
                     fixed: ["client.sessionMode": "desktop", "client.yuv444": true, "client.pointerMode": "absolute",
                             "client.vsync": false, "client.codec": "auto"]),
        ReadyProfile(id: "game", title: "Jogos", symbol: "gamecontroller",
                     detail: "Menos atraso e mouse de jogo",
                     fixed: ["client.sessionMode": "game", "client.yuv444": false, "client.pointerMode": "relative",
                             "client.vsync": false])
    ]
}

struct CustomProfile {
    let id: String
    var name: String
    var values: [String: Any]
}

// Reads and writes the client settings through the profile in use: a ready one answers with its fixed
// values, a custom one keeps its own copy, and anything else goes to the general settings.
final class ProfileStore {
    static let maxProfiles = 12
    static let maxName = 32
    static let listKey = "client.profiles"
    static let activeKey = "client.profile"
    // Screen, video, audio and input. The extras and the overlay are the same for every profile.
    static let scope: Set<String> = [
        "client.resolution", "client.customWidth", "client.customHeight", "client.resolutionScale", "client.fps",
        "client.bitrate", "client.fixedRate", "client.codec", "client.displayTarget", "client.matchDisplay",
        "client.windowMode", "client.fullscreen", "client.onlyVirtual", "client.sessionMode", "client.yuv444",
        "client.hdr", "client.vsync", "client.framePacing", "client.audio", "client.muteHost", "client.audioChannels",
        "client.mic", "client.pointerMode", "client.rawMouse", "client.captureSystemShortcuts",
        "client.commandAsControl", "client.macShortcuts", "client.gamepads", "client.rumble"
    ]

    private let defaults: UserDefaults
    private(set) var custom: [CustomProfile] = []
    private(set) var activeID = "auto"

    init(defaults: UserDefaults) {
        self.defaults = defaults
        for case let item as [String: Any] in defaults.array(forKey: Self.listKey) ?? [] where custom.count < 32 {
            guard let id = item["id"] as? String, !id.isEmpty, !exists(id) else { continue }
            custom.append(CustomProfile(id: id, name: Self.cleanName(item["name"] as? String ?? ""),
                                        values: item["values"] as? [String: Any] ?? [:]))
        }
        if let stored = defaults.string(forKey: Self.activeKey) {
            activeID = exists(stored) ? stored : "auto"
        } else {
            adoptOlderSettings()
        }
    }

    var ready: ReadyProfile? { ReadyProfile.all.first { $0.id == activeID } }
    var activeTitle: String { title(activeID) }

    func exists(_ id: String) -> Bool {
        ReadyProfile.all.contains { $0.id == id } || custom.contains { $0.id == id }
    }

    func title(_ id: String) -> String {
        ReadyProfile.all.first { $0.id == id }?.title ?? custom.first { $0.id == id }?.name ?? ""
    }

    func isFixed(_ key: String) -> Bool { ready?.fixed[key] != nil }

    static func cleanName(_ raw: String) -> String {
        let name = String(SavedDeviceStore.sanitizeName(raw).prefix(maxName)).trimmingCharacters(in: .whitespaces)
        return name.isEmpty ? "Meu perfil" : name
    }

    private func freeName(_ raw: String, except id: String? = nil) -> String {
        let name = Self.cleanName(raw)
        let taken = Set((ReadyProfile.all.map(\.title) + custom.filter { $0.id != id }.map(\.name)).map { $0.lowercased() })
        guard taken.contains(name.lowercased()) else { return name }
        return (2...).lazy.map { "\(name.prefix(Self.maxName - 4)) \($0)" }.first { !taken.contains($0.lowercased()) }!
    }

    // MARK: - Choosing and editing

    func choose(_ id: String) {
        guard exists(id) else { return }
        activeID = id
        defaults.set(id, forKey: Self.activeKey)
    }

    // The new profile starts as a copy of what is in use now.
    @discardableResult
    func create(_ name: String) -> String {
        let values = Self.scope.reduce(into: [String: Any]()) { $0[$1] = object(forKey: $1) }
        let profile = CustomProfile(id: UUID().uuidString, name: freeName(name), values: values)
        custom.append(profile)
        persist()
        choose(profile.id)
        return profile.id
    }

    func rename(_ id: String, _ name: String) {
        guard let index = custom.firstIndex(where: { $0.id == id }) else { return }
        custom[index].name = freeName(name, except: id)
        persist()
    }

    func remove(_ id: String) {
        guard let index = custom.firstIndex(where: { $0.id == id }) else { return }
        custom.remove(at: index)
        persist()
        if activeID == id { choose("auto") }
    }

    private func persist() {
        defaults.set(custom.map { ["id": $0.id, "name": $0.name, "values": $0.values] as [String: Any] }, forKey: Self.listKey)
    }

    // MARK: - Settings through the profile

    private func customIndex(_ key: String) -> Int? {
        Self.scope.contains(key) ? custom.firstIndex { $0.id == activeID } : nil
    }

    func object(forKey key: String) -> Any? {
        if let fixed = ready?.fixed[key] { return fixed }
        if let index = customIndex(key), let value = custom[index].values[key] { return value }
        return defaults.object(forKey: key)
    }
    func string(forKey key: String) -> String? { object(forKey: key) as? String }
    func bool(forKey key: String) -> Bool { object(forKey: key) as? Bool ?? false }
    func integer(forKey key: String) -> Int { object(forKey: key) as? Int ?? 0 }

    func set(_ value: Any, forKey key: String) {
        guard !isFixed(key) else { return }
        guard let index = customIndex(key) else { return defaults.set(value, forKey: key) }
        if let old = custom[index].values[key] as? NSObject, old.isEqual(value) { return }
        custom[index].values[key] = value
        persist()
    }

    // MARK: - Settings from before the profiles

    // Nothing anyone set by hand is lost: a mix no ready profile has becomes a custom one.
    private func adoptOlderSettings() {
        let game = defaults.string(forKey: "client.sessionMode") == "game"
        let sharp = defaults.bool(forKey: "client.yuv444")
        let mouse = defaults.string(forKey: "client.pointerMode") ?? "auto"
        let codec = defaults.string(forKey: "client.codec") ?? "auto"
        let vsync = defaults.bool(forKey: "client.vsync")
        if game, !sharp, !vsync, mouse != "absolute" {
            choose("game")
        } else if !game, !vsync, codec == "auto", mouse == "auto", !sharp {
            choose("auto")
        } else if !game, !vsync, codec == "auto" || codec == "hevc", mouse != "relative", sharp {
            choose(mouse == "auto" ? "auto" : "desktop")
        } else {
            activeID = ""
            create("Meus ajustes")
        }
    }
}
