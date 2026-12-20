import Foundation

struct AppCatalog {
    struct Request: Identifiable {
        let id = UUID()
        let catalog: UUID
        let index: Int
        let name: String
        let close: Bool
    }

    private enum Outcome: String, Decodable {
        case state, opened, resumed, denied, failed, closing, closed, busy, unavailable
    }
    private struct Update: Decodable {
        let v: Int
        let running, owned: [Int]
        let result: Outcome
        let index: Int
    }

    enum Availability {
        case inactive, waiting, unavailable, empty, delayed, ready

        var notice: String? {
            switch self {
            case .inactive, .ready: return nil
            case .waiting: return "Buscando aplicativos no Mac…"
            case .unavailable: return "Biblioteca indisponível. Confira o acesso e a seleção de apps no Mac."
            case .empty: return "O Mac não compartilhou nenhum aplicativo."
            case .delayed: return "O Mac ainda não enviou a lista de aplicativos."
            }
        }
    }
    private(set) var availability = Availability.inactive

    mutating func authorize(_ allowed: Bool) {
        self = AppCatalog()
        availability = allowed ? .waiting : .unavailable
    }

    mutating func checkDelivery() {
        if availability == .waiting { availability = .delayed }
    }

    private(set) var revision = UUID()
    private(set) var names: [String] = []
    private(set) var running = Set<Int>()
    private(set) var owned = Set<Int>()
    private(set) var hasStatus = false
    private(set) var pending: Request?
    private(set) var message = ""

    func request(_ index: Int, close: Bool = false) -> Request? {
        guard names.indices.contains(index), !close || owned.contains(index), pending == nil else { return nil }
        return Request(catalog: revision, index: index, name: names[index], close: close)
    }

    mutating func submit(_ request: Request, send: (UInt8, Bool) -> Bool) {
        guard request.catalog == revision, self.request(request.index, close: request.close) != nil else {
            message = "A lista mudou. Confira os aplicativos disponíveis."
            return
        }
        guard send(UInt8(request.index), request.close) else {
            message = "Não foi possível enviar o pedido. Tente novamente."
            return
        }
        if hasStatus {
            pending = request
            message = "Aguardando aprovação no Mac para \(request.name)…"
        } else {
            message = "Pedido enviado. Confira a confirmação no Mac."
        }
    }

    mutating func expire(_ id: UUID) {
        if pending?.id == id {
            pending = nil
            message = "Sem resposta do Mac. Confira o aplicativo antes de tentar de novo."
        }
    }

    mutating func receive(_ json: String) {
        guard availability != .unavailable && availability != .inactive else { return }
        // Never offer to close an app on the strength of a stale snapshot.
        owned.removeAll()
        guard json.utf8.count <= 4096 else { return }
        let data = Data(json.utf8)
        let decoder = JSONDecoder()
        if let list = try? decoder.decode([String].self, from: data) {
            guard list.count <= 24, list.allSatisfy({
                !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty &&
                $0.unicodeScalars.allSatisfy { scalar in
                    scalar.properties.generalCategory != .control && scalar.properties.generalCategory != .format
                }
            }) else { return }
            self = AppCatalog()
            availability = list.isEmpty ? .empty : .ready
            names = list
            return
        }
        guard let update = try? decoder.decode(Update.self, from: data), update.v == 1,
              !names.isEmpty, update.running.count <= names.count,
              update.running.allSatisfy(names.indices.contains),
              Set(update.running).count == update.running.count,
              Set(update.owned).count == update.owned.count,
              Set(update.owned).isSubset(of: update.running),
              update.result == .state ? update.index == -1 : names.indices.contains(update.index)
        else { return }
        hasStatus = true
        running = Set(update.running)
        owned = Set(update.owned)
        guard update.result != .state else { return }
        if let pending, pending.index != update.index { return }
        let name = names[update.index]
        switch update.result {
        case .state: return
        case .opened: message = "\(name) foi aberto no Mac."
        case .resumed: message = "\(name) voltou ao primeiro plano."
        case .denied: message = "O Mac recusou o pedido para \(name)."
        case .failed: message = "O Mac não conseguiu concluir o pedido para \(name)."
        case .closing: message = "Confira se \(name) pediu para salvar o progresso no Mac."
        case .closed: message = "\(name) foi encerrado."
        case .busy: message = "Há outro pedido aguardando aprovação no Mac."
        case .unavailable: message = "\(name) não está disponível para essa ação."
        }
        if update.result != .closing { pending = nil }
    }
}
