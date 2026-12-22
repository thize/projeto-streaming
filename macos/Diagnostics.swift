import Cocoa
import UniformTypeIdentifiers

// Export only fields from the public diagnostic contract. Never copy process
// output, peer state, paths, clipboard or application logs into this report.
struct NetworkReport: Codable {
    struct Sample: Codable {
        let rtt_ms, jitter_ms, drop_pct, delivered, lost, recovered, wire_bytes: UInt64
    }
    let schema, abi: UInt32
    let os: String
    let executable_sha256: [UInt8]
    let samples: [Sample]

    static func filtered(_ bytes: Data) throws -> Data {
        let report = try JSONDecoder().decode(Self.self, from: bytes)
        guard report.schema == 1, report.abi == 1, report.os == "MacOS",
              report.executable_sha256.count == 32, report.samples.count == 20,
              report.samples.allSatisfy({ $0.drop_pct <= 100 }) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        return try encoder.encode(report)
    }

    static func run(tool: URL) throws -> Data {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false,
                                               attributes: [.posixPermissions: 0o700])
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = directory.appendingPathComponent("result.json")
        let job = Process()
        job.executableURL = tool
        job.arguments = ["diagnose",file.path]
        job.standardInput = FileHandle.nullDevice
        job.standardOutput = FileHandle.nullDevice
        job.standardError = FileHandle.nullDevice
        try job.run()
        job.waitUntilExit()
        guard job.terminationReason == .exit, job.terminationStatus == 0 else {
            throw CocoaError(.fileReadUnknown)
        }
        return try filtered(Data(contentsOf: file))
    }
}

final class Diagnostics: NSObject {
    static var logDirectoryURL: URL {
        let base = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library")
        return base.appendingPathComponent("Logs/Stream", isDirectory: true)
    }

    // A página de Logs troca o botão pelo dela e recebe o relatório para mostrar os cenários.
    var button = NSButton(title: "Diagnóstico…", target: nil, action: nil)
    var onReport: ((Data) -> Void)?
    let logsButton = NSButton(title: "Abrir Pasta de Logs…", target: nil, action: nil)

    override init() {
        super.init()
        button.frame = NSMakeRect(302, 517, 140, 32)
        button.target = self
        button.action = #selector(start)
        button.toolTip = "Simular 20 condições de rede e revisar o relatório local"

        logsButton.target = self
        logsButton.action = #selector(openLogsFolder)
        logsButton.toolTip = "Abrir ~/Library/Logs/Stream no Finder"
    }

    @objc func openLogsFolder() {
        let dir = Self.logDirectoryURL
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        NSWorkspace.shared.open(dir)
    }

    @objc func start() {
        guard let window = button.window, let executable = Bundle.main.executableURL else { return }
        let tool = executable.deletingLastPathComponent().appendingPathComponent("stream")
        button.isEnabled = false
        DispatchQueue.global(qos: .userInitiated).async {
            let bytes = try? NetworkReport.run(tool: tool)
            DispatchQueue.main.async {
                self.button.isEnabled = true
                guard window.isVisible else { return }
                guard let bytes else {
                    self.failure(window,"Não foi possível executar o teste local.")
                    return
                }
                self.onReport?(bytes)
                self.preview(bytes).beginSheetModal(for: window) { response in
                    guard response == .alertFirstButtonReturn else { return }
                    let panel = NSSavePanel()
                    panel.allowedContentTypes = [.json]
                    panel.nameFieldStringValue = "Stream-diagnostico.json"
                    panel.beginSheetModal(for: window) { choice in
                        guard choice == .OK, let path = panel.url else { return }
                        do { try bytes.write(to: path, options: .atomic) }
                        catch { self.failure(window,"Não foi possível salvar. Confira o acesso à pasta.") }
                    }
                }
            }
        }
    }

    func preview(_ data: Data) -> NSAlert {
        let alert = NSAlert()
        alert.messageText = "Diagnóstico local"
        alert.informativeText = "O teste simulou 20 condições de rede. A conexão atual não foi medida. O arquivo contém os resultados, o sistema, a versão do formato e o identificador do executável. Nada é enviado."
        let area = NSScrollView(frame: NSMakeRect(0,0,360,210))
        area.hasVerticalScroller = true
        let text = NSTextView(frame: area.contentView.bounds)
        text.isEditable = false
        text.isSelectable = true
        text.isVerticallyResizable = true
        text.autoresizingMask = [.width]
        text.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        text.string = String(decoding:data,as:UTF8.self)
        area.documentView = text
        alert.accessoryView = area
        alert.addButton(withTitle: "Salvar JSON…")
        alert.addButton(withTitle: "Fechar").keyEquivalent = "\u{1b}"
        return alert
    }

    private func failure(_ window: NSWindow, _ text: String) {
        let alert = NSAlert()
        alert.messageText = text
        alert.beginSheetModal(for: window)
    }
}
