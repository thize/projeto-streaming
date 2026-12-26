import SwiftUI

// First access: the six digits to compare with the ones on the computer.
struct TVConnecting: View {
    @ObservedObject var model: Model

    var body: some View {
        VStack(spacing: 40) {
            if model.code.isEmpty {
                ProgressView("Conectando…")
            } else {
                Text("Compare o código").font(.title2.bold())
                Text(model.code).font(.system(size: 160, weight: .semibold, design: .monospaced))
                    .accessibilityIdentifier("pairing.code")
                Text("Autorize no computador somente se os números coincidirem. O pedido expira em 60 segundos.")
                    .multilineTextAlignment(.center).foregroundStyle(.secondary)
            }
            Button("Cancelar") { model.stop() }
        }
        .padding(80)
        .onExitCommand { model.stop() }
    }
}

// The system keyboard also offers typing on a nearby iPhone.
struct TVAddComputer: View {
    let connect: (String, String) -> Void
    @State private var address = ""
    @State private var secret = ""
    @State private var guest = false
    @Environment(\.dismiss) private var dismiss

    private var token: String? { guest ? AccessForm.code(secret, password: true) : "" }

    var body: some View {
        VStack(spacing: 32) {
            Text("Adicionar por endereço").font(.title2.bold())
            TextField("192.168.1.10 ou fd12::10", text: $address)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .accessibilityIdentifier("access.address")
            if !address.isEmpty && !Discovery.validDestination(address) {
                Text("Confira o IP e a porta. Use um IP local ou público, como 192.168.1.10, 203.0.113.42 ou [fd12::10]:4343.")
                    .font(.callout).foregroundStyle(.red)
            }
            Toggle("Entrar com senha", isOn: $guest)
            if guest {
                SecureField("Senha do computador", text: $secret)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                Text("Use a senha permanente definida no Stream do computador. Esta TV fica registrada. Com a senha compartilhada de um Mac, o acesso é só para visualizar. " + AccessForm.passwordHint)
                    .font(.caption).foregroundStyle(.secondary)
            } else {
                Text("No primeiro acesso, confirme o código no computador e escolha as permissões.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            HStack(spacing: 32) {
                Button("Cancelar") { dismiss() }
                Button("Conectar") {
                    if let token {
                        connect(address, token)
                        dismiss()
                    }
                }
                .disabled(token == nil || !Discovery.validDestination(address))
            }
        }
        .frame(maxWidth: 1100)
        .padding(80)
    }
}
