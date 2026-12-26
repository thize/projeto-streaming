import SwiftUI

struct TVHome: View {
    @ObservedObject var model: Model
    @AppStorage("favorites") private var favorites = ""
    @State private var adding = false
    @State private var settings = false
    @State private var removing: String?

    private func favorite(_ ip: String) -> Bool { favorites.split(separator: ",").contains(Substring(ip)) }
    private var hosts: [String] {
        Set(model.saved + model.found + model.bonjour).sorted {
            favorite($0) == favorite($1) ? $0 < $1 : favorite($0)
        }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 40) {
                    if !model.error.isEmpty {
                        Label(model.error, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
                        if let ip = model.recoveryIP {
                            Button("Remover registro local", role: .destructive) { removing = ip }
                        }
                    }
                    if !model.saved.isEmpty {
                        section("Meus computadores", hosts.filter { model.saved.contains($0) })
                    }
                    let others = hosts.filter { !model.saved.contains($0) }
                    if !others.isEmpty {
                        section(model.saved.isEmpty ? "Rede local" : "Encontrados na rede", others)
                    }
                    if hosts.isEmpty {
                        Label(model.scanning ? "Buscando na rede local…" : "Nenhum computador encontrado",
                              systemImage: "network").foregroundStyle(.secondary)
                    }
                    HStack(spacing: 32) {
                        Button("Adicionar por endereço", systemImage: "plus.circle") { adding = true }
                        Button("Buscar", systemImage: "arrow.clockwise") { model.refresh() }
                            .disabled(model.scanning)
                        Button("Qualidade", systemImage: "gearshape") { settings = true }
                    }
                    Text("Ative o compartilhamento no computador. No primeiro acesso, compare o código nas duas telas. Segure o clique sobre um computador para ver mais opções.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(48)
            }
            .navigationTitle("Computadores")
        }
        .fullScreenCover(isPresented: $adding) {
            TVAddComputer { address, token in
                if !token.isEmpty { model.clearTemporaryAccess() }
                // Wait for the form to leave before the session takes its place.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { model.start(address, token: token) }
            }
            .background(.background)
        }
        .fullScreenCover(isPresented: $settings) {
            VStack(spacing: 40) {
                Text("Qualidade").font(.title2.bold())
                TVQualityPickers()
                Button("OK") { settings = false }
            }
            .padding(80)
            .background(.background)
        }
        .confirmationDialog("Remover o registro deste aparelho?",
                            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                            titleVisibility: .visible) {
            Button("Esquecer computador", role: .destructive) { if let ip = removing { model.forget(ip) } }
        } message: {
            Text("Para registrar de novo, revogue o acesso também no computador.")
        }
    }

    private func section(_ title: String, _ list: [String]) -> some View {
        VStack(alignment: .leading, spacing: 24) {
            Text(title).font(.headline)
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 420), spacing: 40)], alignment: .leading, spacing: 40) {
                ForEach(list, id: \.self) { ip in card(ip) }
            }
        }
        .focusSection()
    }

    private func card(_ ip: String) -> some View {
        let profile = model.profiles[ip]
        let registered = model.saved.contains(ip)
        let nearby = model.found.contains(ip) || model.bonjour.contains(ip)
        let resume = ip == model.resumeIP
        let status = resume ? "Sessão interrompida · Reconectar"
            : !registered ? "Na rede · Pedir acesso" : nearby ? "Online · Salvo" : "Salvo · Conectar"
        return Button {
            if resume { model.reconnect() } else { model.start(ip) }
        } label: {
            HStack(spacing: 24) {
                Image(systemName: favorite(ip) ? "star.fill" : "desktopcomputer").font(.title2)
                VStack(alignment: .leading, spacing: 8) {
                    Text(profile.title).font(.headline.monospacedDigit())
                    Text(status).font(.caption).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            .padding(32)
            .frame(maxWidth: .infinity, minHeight: 160)
        }
        .buttonStyle(.card)
        .contextMenu {
            Button(favorite(ip) ? "Desafixar" : "Favorito") {
                var list = Set(favorites.split(separator: ",").map(String.init))
                if !list.insert(ip).inserted { list.remove(ip) }
                favorites = list.sorted().joined(separator: ",")
            }
            if !profile.mac.isEmpty {
                Button("Acordar (Wake-on-LAN)") {
                    let mac = profile.mac
                    DispatchQueue.global().async { _ = stream_wake(mac) }
                }
            }
            if registered {
                Button("Esquecer", role: .destructive) { removing = ip }
            }
        }
    }
}
