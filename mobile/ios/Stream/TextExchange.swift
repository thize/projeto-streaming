import SwiftUI

struct TextExchange: View {
    @ObservedObject var model: Model
    let opened: TextMailbox.Access
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var draft = ""
    @State private var reviewed: TextMailbox.Message?
    @State private var failed = false
    @State private var confirmDisable = false

    private var active: Bool {
        phase == .active && model.canExchange(opened)
    }
    private func close() {
        draft = ""
        reviewed = nil
        dismiss()
    }
    private func consume(_ message: TextMailbox.Message, copy: Bool) {
        guard active, let text = model.mailbox.take(message.id, for: opened) else { return }
        if copy {
            UIPasteboard.general.setItems([["public.utf8-plain-text": text]], options: [.localOnly: true])
        }
        reviewed = nil
    }

    var body: some View {
        NavigationStack {
            if active {
                Form {
                    if let message = reviewed {
                        Section("Recebido do computador") {
                            Text(message.body).accessibilityIdentifier("text.preview")
                            if model.mailbox.pending?.id == message.id {
                                Button("Copiar para este aparelho") { consume(message, copy: true) }
                                    .accessibilityIdentifier("text.copy")
                                Button("Descartar", role: .destructive) { consume(message, copy: false) }
                                    .accessibilityIdentifier("text.discard")
                            } else if let latest = model.mailbox.pending {
                                Button("Revisar novo texto") { reviewed = latest }
                                    .accessibilityIdentifier("text.review")
                            }
                        }
                    }
                    Section {
                        TextEditor(text: $draft)
                            .autocorrectionDisabled().textInputAutocapitalization(.never)
                            .frame(minHeight: 100).accessibilityIdentifier("text.draft")
                        Button("Enviar ao computador") {
                            guard active else { return }
                            failed = !model.sendText(draft, for: opened)
                            if !failed { close() }
                        }.disabled(!TextMailbox.valid(draft)).accessibilityIdentifier("text.send")
                        if failed { Text("Não foi possível enviar. Tente de novo.").foregroundStyle(.red) }
                    } header: { Text("Escreva ou cole para revisar") }
                    footer: {
                        Text("\(draft.utf8.count) de 16.384 bytes. O envio pode substituir o texto copiado no computador.")
                        if draft.utf8.contains(0) { Text("Remova os caracteres nulos para enviar.").foregroundStyle(.red) }
                    }
                    Button("Desativar troca de texto", role: .destructive) { confirmDisable = true }
                        .accessibilityIdentifier("text.disable")
                }
                .navigationTitle("Trocar texto").navigationBarTitleDisplayMode(.inline)
                .toolbar { Button("Fechar") { close() } }
                .confirmationDialog("Desativar neste aparelho até sair da sessão?", isPresented: $confirmDisable) {
                    Button("Desativar", role: .destructive) {
                        guard active else { return }
                        model.mailbox.disable()
                        close()
                    }
                    Button("Cancelar", role: .cancel) {}
                } message: {
                    Text("O rascunho e o texto recebido serão apagados. Mensagens já enviadas não podem ser retiradas.")
                }
                .onChange(of: model.mailbox.pending?.id, initial: true) { _,_ in
                    if reviewed == nil { reviewed = model.mailbox.pending }
                }
            } else { Color.black }
        }
        .onChange(of: active) { _, allowed in if !allowed { close() } }
    }
}
