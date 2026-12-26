import SwiftUI

struct TVPanel: View {
    @ObservedObject var model: Model
    @ObservedObject var panel: TVPanelModel
    let player: Player?
    @AppStorage("tvMuted") private var muted = false
    @FocusState private var focus: String?

    var body: some View {
        VStack(spacing: 32) {
            Spacer()
            VStack(spacing: 28) {
                switch panel.state.page ?? .main {
                case .main: main
                case .quality: quality
                case .info: info
                }
            }
            .padding(40)
            .frame(maxWidth: .infinity)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 28))
            .focusSection()
        }
        .padding(48)
        .onAppear { focus = "resume" }
        .onExitCommand {
            if panel.state.back() { panel.resume() }
        }
        .onPlayPauseCommand { panel.resume() }
    }

    @ViewBuilder
    private var main: some View {
        Text(model.profiles[model.worker?.ip ?? ""].title).font(.headline)
        HStack(spacing: 28) {
            Button("Continuar") { panel.resume() }.focused($focus, equals: "resume")
            Button("Qualidade") { panel.state.show(.quality) }
            Button(model.audioPaused ? "Retomar áudio" : muted ? "Ligar som" : "Silenciar") {
                panel.toggleSound()
            }
            Button("Informações") { panel.state.show(.info) }
            if model.role != "Observador" {
                Button(panel.scrolling ? "Rolagem: ligada" : "Rolagem: desligada") { panel.scrolling.toggle() }
            }
            Button("Sair", role: .destructive) { panel.leave() }
        }
        Text(model.role == "Observador" ? "Acesso somente para visualizar."
             : panel.scrolling ? "Deslizar gira a roda do mouse. Clique e segure para o botão direito."
             : "Deslize para mover. Clique para o botão esquerdo, segure para o direito, pressione e deslize para arrastar.")
            .font(.caption).foregroundStyle(.secondary).multilineTextAlignment(.center)
    }

    @ViewBuilder
    private var quality: some View {
        TVQualityPickers()
        Button("Voltar") { panel.state.show(.main) }.focused($focus, equals: "back")
            .onAppear { focus = "back" }
    }

    private var info: some View {
        VStack(spacing: 12) {
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(lines, id: \.self) { Text($0).font(.callout.monospacedDigit()) }
                }
            }
            Button("Voltar") { panel.state.show(.main) }.focused($focus, equals: "back")
                .onAppear { focus = "back" }
        }
    }

    private var lines: [String] {
        let metrics = player?.overlayMetrics
        let data = StreamOverlayData(
            codec: model.codec, width: Int(model.dimensions.width), height: Int(model.dimensions.height),
            rxFPS: metrics?.rxFPS ?? 0, renderFPS: metrics?.renderFPS ?? 0, fpsLimit: 0,
            bitrate: model.bitrate, rttMs: model.rtt, decodeAvgMs: metrics?.decodeAvgMs ?? 0,
            superseded: metrics?.superseded ?? 0, gpuErrors: metrics?.gpuErrors ?? 0,
            thermalState: ProcessInfo.processInfo.thermalState.rawValue, batteryPercent: nil)
        var lines = [
            "Vídeo: " + StreamOverlayFormatter.videoLine(data),
            "FPS: " + StreamOverlayFormatter.fpsLine(data),
            "Taxa: " + StreamOverlayFormatter.bitrateLine(data),
            "Latência: " + StreamOverlayFormatter.latencyLine(data),
            "Quadros: " + StreamOverlayFormatter.framesLine(data),
            "Memória: " + Self.memory,
            "Térmico: " + StreamOverlayFormatter.thermalLabel(data.thermalState),
        ]
        if !model.sound.isEmpty { lines.append("Som: " + model.sound) }
        if let target = model.videoTarget { lines.append(target.description) }
        return lines
    }

    // The footprint the system counts against the app.
    private static var memory: String {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        let result = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        guard result == KERN_SUCCESS else { return "—" }
        return "\(info.phys_footprint / 1_048_576) MB"
    }
}

struct TVQualityPickers: View {
    @AppStorage("videoResolution") private var resolution = "auto"
    @AppStorage("videoFps") private var fps = 60
    @AppStorage("videoMbps") private var mbps = 0

    var body: some View {
        VStack(spacing: 20) {
            Picker("Resolução", selection: $resolution) {
                Text("Automática (Full HD)").tag("auto")
                Text("Do computador").tag("computer")
                Text("HD").tag("hd")
            }
            Picker("Quadros por segundo", selection: $fps) {
                Text("30 fps").tag(30)
                Text("60 fps").tag(60)
            }
            Picker("Taxa de vídeo", selection: $mbps) {
                Text("Automática").tag(0)
                ForEach([5, 10, 20, 40], id: \.self) { Text("\($0) Mbps").tag($0) }
            }
            Text("Vale a partir da próxima sessão com um computador registrado.")
                .font(.caption).foregroundStyle(.secondary)
        }
        .pickerStyle(.segmented)
    }
}
