import SwiftUI

struct PreferenceTransfer: View {
    @Binding var audio: Bool
    @Binding var absolute: Bool
    @Binding var order: String
    @State private var code = ""
    @State private var previous: Preferences?
    @State private var restored = false
    @FocusState private var editing: Bool

    private var current: Preferences { Preferences(audio:audio,absolute:absolute,order:order) }
    private var proposed: Preferences? {
        Preferences.parse(code.trimmingCharacters(in:.whitespacesAndNewlines))
    }
    private func apply(_ value: Preferences) {
        audio = value.audio
        absolute = value.absolute
        order = value.order
        code = ""
        editing = false
    }
    var body: some View {
        Form {
            Section {
                TextField("Cole o código de outro aparelho",text:$code)
                    .accessibilityIdentifier("transfer.code")
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                    .keyboardType(.asciiCapable).focused($editing)
                    .onSubmit { editing = false }
                    .onChange(of:code) { _, value in
                        if !value.isEmpty { restored = false }
                    }
                if let value = proposed {
                    LabeledContent("Áudio",value:value.audio ? "Ligado" : "Desligado")
                    LabeledContent("Ponteiro",value:value.absolute ? "Toque direto" : "Touchpad")
                    LabeledContent("Botões",value:value.order.compactMap(\.wholeNumberValue).map(controlLabel).joined(separator:" "))
                    if value == current {
                        Text("Os ajustes já são iguais.").foregroundStyle(.secondary)
                    } else {
                        Button("Aplicar ajustes") {
                            previous = current
                            apply(value)
                        }.accessibilityIdentifier("transfer.apply")
                    }
                } else if !code.isEmpty {
                    Label("Código inválido. Confira os números e os traços.",systemImage:"exclamationmark.circle")
                        .foregroundStyle(.red).accessibilityIdentifier("transfer.invalid")
                } else if let previous {
                    Text("Ajustes aplicados.").accessibilityIdentifier("transfer.applied")
                    Button("Desfazer importação") {
                        apply(previous)
                        self.previous = nil
                        restored = true
                    }
                } else if restored {
                    Text("Ajustes anteriores restaurados.")
                }
            } header: { Text("Receber ajustes") } footer: {
                Text("Só o áudio, o ponteiro e a ordem dos botões mudam. Os perfis por computador continuam valendo.")
            }
            Section {
                Text(current.code).font(.body.monospaced()).textSelection(.enabled)
                    .accessibilityIdentifier("transfer.current")
                ShareLink(item:current.code) { Label("Compartilhar ajustes",systemImage:"square.and.arrow.up") }
            } header: { Text("Neste aparelho") } footer: {
                Text("O código funciona sem internet no iPhone, iPad e Android. Não inclui senhas, computadores ou permissões.")
            }
        }
        .navigationTitle("Transferir ajustes")
        .navigationBarTitleDisplayMode(.inline)
        .scrollDismissesKeyboard(.interactively)
        .toolbar {
            ToolbarItemGroup(placement:.keyboard) {
                Spacer()
                Button("Concluir") { editing = false }
            }
        }
    }
}
