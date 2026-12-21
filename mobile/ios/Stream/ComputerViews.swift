import SwiftUI

struct ComputerRow: View {
    let profile: ComputerProfile
    let nearby, registered, favorite, quick, resume: Bool
    let connect: () -> Void
    let edit: () -> Void

    private var status: String {
        if resume { return "Sessão interrompida" }
        if !registered { return "Na rede · Pedir acesso" }
        return nearby ? "Online · Salvo" : "Salvo · Toque para conectar"
    }
    private var title: String { resume ? "Reconectar" : "Conectar" }
    private var details: some View {
        HStack(spacing: 10) {
            Image(systemName: favorite ? "star.fill" : "desktopcomputer")
                .font(.title3).frame(width: 26)
                .foregroundStyle(favorite ? Color.orange : Color.accentColor)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(profile.title).font(.headline.monospacedDigit())
                if !profile.name.isEmpty {
                    Text(profile.ip).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
                HStack(spacing: 5) {
                    Circle().fill(nearby ? Color.green : Color.secondary).frame(width: 7,height: 7)
                        .accessibilityHidden(true)
                    Text(status).font(.footnote).foregroundStyle(.secondary)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .frame(minHeight: 44).contentShape(Rectangle())
    }
    private var primary: some View {
        Button(action: connect) {
            Text(title).font(.subheadline.weight(.semibold))
                .padding(.horizontal, 14).frame(minHeight: 44)
                .foregroundStyle(.white)
                .background(Color(red: 0.04,green: 0.36,blue: 0.76), in: RoundedRectangle(cornerRadius: 12))
        }.buttonStyle(.plain).accessibilityHint(profile.title)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                if quick {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 10) {
                            details.fixedSize(horizontal: true,vertical: false)
                            Spacer(minLength: 0)
                            primary
                        }
                        VStack(alignment: .leading,spacing: 8) { details; primary }
                    }
                } else {
                    Button(action: connect) { details }
                        .buttonStyle(.plain).accessibilityHint(registered ? "Conectar ao computador" : "Pedir acesso")
                }
                if registered {
                    Button(action: edit) {
                        Image(systemName: "slider.horizontal.3").frame(width: 44,height: 44)
                    }
                    .buttonStyle(.borderless).accessibilityLabel("Personalizar \(profile.title)")
                } else {
                    Image(systemName: "chevron.right").foregroundStyle(.tertiary).accessibilityHidden(true)
                }
            }
        }
        .padding(.vertical, 4)
    }
}

struct ComputerEditor: View {
    @Environment(\.dismiss) private var dismiss
    @State var profile: ComputerProfile
    let save: (ComputerProfile) -> Void
    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Nome neste aparelho",text:$profile.name)
                        .onChange(of:profile.name) { _,name in
                            if name.count > 48 { profile.name = String(name.prefix(48)) }
                        }
                    LabeledContent("Endereço",value:profile.ip)
                    TextField("MAC para Wake-on-LAN (opcional)",text:$profile.mac)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .onChange(of:profile.mac) { _,val in
                            if val.count > 17 { profile.mac = String(val.prefix(17)) }
                        }
                } header: { Text("Computador") }
                Section {
                    Picker("Som",selection:$profile.audio) {
                        Text("Padrão").tag(nil as Bool?)
                        Text("Ouvir").tag(true as Bool?)
                        Text("Silenciar").tag(false as Bool?)
                    }
                    Picker("Ponteiro",selection:$profile.absolute) {
                        Text("Padrão").tag(nil as Bool?)
                        Text("Toque direto").tag(true as Bool?)
                        Text("Touchpad").tag(false as Bool?)
                    }
                    Button("Usar ajustes gerais") { profile.audio = nil; profile.absolute = nil }
                } header: { Text("Neste computador") } footer: {
                    Text("As permissões de microfone, câmera, biblioteca e texto continuam valendo por uma sessão.")
                }
            }
            .navigationTitle("Personalizar").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement:.cancellationAction) { Button("Cancelar") { dismiss() } }
                ToolbarItem(placement:.confirmationAction) { Button("Salvar") { save(profile); dismiss() } }
            }
        }.presentationDetents([.medium,.large])
    }
}
