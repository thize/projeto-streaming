import SwiftUI
import UniformTypeIdentifiers

final class EnergyRecording: ObservableObject {
    @Published var armed = false
    @Published private(set) var recording = false
    @Published private(set) var report: EnergyLog?
    private var log = EnergyLog(economy:false)
    private weak var player: Player?
    private var timer: Timer?
    private var restoreIdle = false
    private var restoreBattery = false
    private var showingMetrics = false

    func metricsVisible(_ visible: Bool) {
        showingMetrics = visible
        updateBattery()
    }
    private func updateBattery() {
        let device = UIDevice.current
        if recording || showingMetrics {
            if !device.isBatteryMonitoringEnabled {
                restoreBattery = true
                device.isBatteryMonitoringEnabled = true
            }
        } else if restoreBattery {
            device.isBatteryMonitoringEnabled = false
            restoreBattery = false
        }
    }
    func start(_ source: Player) {
        guard armed, !recording, report == nil else { return }
        armed = false
        player = source
        recording = true
        log = EnergyLog(economy:UserDefaults.standard.bool(forKey:"economy"))
        restoreIdle = !UIApplication.shared.isIdleTimerDisabled
        UIApplication.shared.isIdleTimerDisabled = true
        updateBattery()
        capture()
        let clock = Timer(timeInterval:30,repeats:true) { [weak self] _ in self?.capture() }
        clock.tolerance = 1
        RunLoop.main.add(clock,forMode:.common)
        timer = clock
    }
    func interrupted() {
        if recording { log.interrupt() }
    }
    private func capture() {
        guard recording, let player else { return }
        let device = UIDevice.current
        let power: Bool?
        switch device.batteryState {
        case .charging, .full: power = true
        case .unplugged: power = false
        default: power = nil
        }
        let process = ProcessInfo.processInfo
        log.sample(now:process.systemUptime, frames:player.completedFrameCount,
                   battery:device.batteryLevel, thermal:process.thermalState.rawValue,
                   charging:power, brightness:Double(UIScreen.main.brightness))
    }
    func finish() {
        guard recording else { return }
        timer?.invalidate()
        timer = nil
        capture()
        report = log
        #if DEBUG && targetEnvironment(simulator)
        if ProcessInfo.processInfo.environment["STREAM_TEST_ENERGY"] == "csv" {
            let url = URL.cachesDirectory.appending(path:"stream-test-energy.csv")
            try? EnergyCSV(log).data.write(to:url,options:.atomic)
        }
        #endif
        player = nil
        recording = false
        if restoreIdle { UIApplication.shared.isIdleTimerDisabled = false }
        updateBattery()
    }
    func clear() {
        guard !recording else { return }
        report = nil
        log = EnergyLog(economy:false)
    }
}

private struct EnergyCSV: FileDocument {
    static let readableContentTypes: [UTType] = [.commaSeparatedText]
    var data: Data
    init(_ log: EnergyLog?) { data = Data((log?.csv ?? "").utf8) }
    init(configuration: ReadConfiguration) throws {
        guard let bytes = configuration.file.regularFileContents else { throw CocoaError(.fileReadCorruptFile) }
        data = bytes
    }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents:data)
    }
}

struct EnergySettings: View {
    @ObservedObject var measurement: EnergyRecording
    @State private var exporting = false
    @State private var deleting = false
    @State private var failed = false
    var body: some View {
        Form {
            if let log = measurement.report {
                Section("Última medição") {
                    LabeledContent("Perfil",value:log.economy ? "Econômico" : "Automático")
                    LabeledContent("Duração",value:Duration.seconds(log.elapsedMS / 1000).formatted(.time(pattern:.hourMinuteSecond)))
                    LabeledContent("Amostras",value:String(log.count))
                    LabeledContent("Interrupções",value:String(log.interruptions))
                    Button("Salvar CSV",systemImage:"square.and.arrow.down") { exporting = true }
                    Button("Descartar medição",role:.destructive) { deleting = true }
                    if failed { Text("Não foi possível salvar. Tente novamente.").foregroundStyle(.red) }
                }
                Section("Desempenho na sessão") {
                    if let fps = log.averageFPS {
                        LabeledContent("Média de vídeo", value:String(format:"%.1f fps", fps))
                            .accessibilityIdentifier("energy.fps")
                    }
                    if let sustained = log.sustainedFPS {
                        LabeledContent("Após 30 min", value:String(format:"%.1f fps", sustained))
                    }
                    LabeledContent("Quadros concluídos", value:String(log.frameCount))
                    if let drop = log.batteryDrop {
                        LabeledContent("Queda de bateria", value:"\(drop) p.p.")
                    } else {
                        Text("Para medir a queda de bateria, use o aparelho fora da tomada e mantenha a leitura de carga disponível e sem aumentos.")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                    if log.gapCount > 0 {
                        Label("Intervalos de coleta acima de 45 s: \(log.gapCount)", systemImage:"clock.badge.exclamationmark")
                    }
                    if log.stalled {
                        Label("Houve ao menos 30 s sem avanço na contagem de quadros.", systemImage:"exclamationmark.triangle")
                    }
                }
                Text("A medição fica na memória até você descartá-la ou o app ser encerrado. Salve o CSV antes de iniciar outra.")
            } else {
                Section {
                    Toggle("Medir a próxima sessão",isOn:$measurement.armed)
                        .accessibilityIdentifier("energy.arm")
                } footer: {
                    Text("A tela ficará ligada durante a medição. Ao sair da sessão, volte aqui para salvar o relatório.")
                }
            }
            Section("O que é registrado") {
                Text("A cada 30 segundos, o app registra duração, perfil, quadros distintos concluídos pelo Metal, bateria, carregamento, estado térmico, brilho e interrupções.")
                Text("Campos indisponíveis ficam vazios. O relatório não inclui endereços, convites ou conteúdo da sessão.")
            }
        }
        .navigationTitle("Autonomia").navigationBarTitleDisplayMode(.inline)
        .fileExporter(isPresented:$exporting,document:EnergyCSV(measurement.report),
                      contentType:.commaSeparatedText,defaultFilename:measurement.report?.economy == true ? "economy" : "auto") {
            if case .failure = $0 { failed = true } else { failed = false }
        }
        .confirmationDialog("Descartar esta medição?",isPresented:$deleting,titleVisibility:.visible) {
            Button("Descartar",role:.destructive) { measurement.clear(); failed = false }
        }
    }
}
