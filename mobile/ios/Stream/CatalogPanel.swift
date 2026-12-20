import SwiftUI

struct CatalogPanel: View {
    let catalog: AppCatalog
    let submit: (AppCatalog.Request) -> Void
    @State private var confirmation: AppCatalog.Request?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase

    var body: some View {
        NavigationStack {
            List {
                Section {
                    ForEach(catalog.names.indices, id: \.self) { index in
                        row(index)
                    }
                } header: {
                    Text(catalog.names.count == 1 ? "1 aplicativo" : "\(catalog.names.count) aplicativos")
                } footer: {
                    Text("O Mac pede confirmação para cada ação. O controle continua no aplicativo escolhido no Mac.")
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if !catalog.message.isEmpty {
                    HStack(spacing: 10) {
                        if catalog.pending != nil { ProgressView() }
                        else { Image(systemName: "info.circle").foregroundStyle(accent).accessibilityHidden(true) }
                        Text(catalog.message).font(.callout)
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("catalog.feedback")
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding().background(.regularMaterial)
                }
            }
            .navigationTitle("Aplicativos do Mac")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Voltar") { dismiss() } }
            }
            .alert(item: $confirmation) { request in
                Alert(title: Text("Pedir para encerrar \(request.name)?"),
                      message: Text("Salve seu progresso antes de continuar. O Mac ainda precisa aprovar o pedido."),
                      primaryButton: .destructive(Text("Pedir encerramento")) { submit(request) },
                      secondaryButton: .cancel(Text("Cancelar")))
            }
            .onChange(of: catalog.owned) { _, allowed in
                if let current = confirmation, !allowed.contains(current.index) { confirmation = nil }
            }
            .onChange(of: catalog.revision) { _,_ in confirmation = nil }
        }
        .overlay { if phase != .active { Color.black.ignoresSafeArea() } }
        .preferredColorScheme(.dark)
    }

    private let accent = Color(red: 0.38, green: 0.72, blue: 1)

    private func row(_ index: Int) -> some View {
        let name = catalog.names[index]
        let running = catalog.running.contains(index)
        return VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Image(systemName: running ? "play.fill" : "app")
                    .frame(width: 38, height: 38)
                    .foregroundStyle(running ? accent : Color.secondary)
                    .background(.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 11))
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 3) {
                    Text(name).font(.headline)
                    if catalog.hasStatus {
                        Text(catalog.owned.contains(index) ? "Aberto pelo Stream" : running ? "Em execução" : "Disponível")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                }.accessibilityElement(children: .combine)
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) { actions(index) }.fixedSize(horizontal: true, vertical: false)
                VStack(alignment: .leading, spacing: 8) { actions(index) }
            }
            .font(.subheadline.weight(.semibold))
            .buttonStyle(.plain)
            .disabled(catalog.pending != nil || phase != .active)
        }.padding(.vertical, 7)
    }

    @ViewBuilder private func actions(_ index: Int) -> some View {
        Button {
            if let request = catalog.request(index) { submit(request) }
        } label: {
            Text(catalog.hasStatus ? (catalog.running.contains(index) ? "Retomar" : "Abrir") : "Abrir ou retomar")
                .foregroundStyle(Color(red: 0.02, green: 0.09, blue: 0.18))
                .padding(.horizontal, 18).frame(minHeight: 44)
                .background(accent, in: Capsule())
        }.accessibilityIdentifier("catalog.open.\(index)")
        if catalog.owned.contains(index) {
            Button(role: .destructive) {
                confirmation = catalog.request(index, close: true)
            } label: {
                Text("Encerrar…").foregroundStyle(.red)
                    .padding(.horizontal, 12).frame(minHeight: 44)
                    .background(.red.opacity(0.1), in: Capsule())
            }
            .accessibilityIdentifier("catalog.close.\(index)")
        }
    }
}

#if DEBUG && targetEnvironment(simulator)
// No network, credentials or host processes. Exercise the same UI and parser.
struct CatalogFixture: View {
    @State private var catalog = AppCatalog()
    var body: some View {
        CatalogPanel(catalog: catalog) { request in
            catalog.submit(request) { _,_ in true }
            if request.close {
                catalog.receive(#"{"v":1,"running":[1],"owned":[],"result":"closed","index":0}"#)
            } else if request.index == 0 {
                catalog.receive(#"{"v":1,"running":[0,1],"owned":[0],"result":"opened","index":0}"#)
            } else {
                catalog.receive(#"{"v":1,"running":[1],"owned":[],"result":"denied","index":1}"#)
            }
        }
        .onAppear {
            catalog.authorize(true)
            catalog.receive(#"["Trilha.app","Editor.app"]"#)
            catalog.receive(#"{"v":1,"running":[1],"owned":[],"result":"state","index":-1}"#)
        }
    }
}
#endif
