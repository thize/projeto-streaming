import Cocoa
import UniformTypeIdentifiers

// Logs de sessão em tabela ordenável, com filtros, exportação e o diagnóstico local.
struct LogEntry: Equatable {
    enum Level: Int {
        case error, warn, info, debug

        var title: String {
            switch self {
            case .error: return "ERRO"
            case .warn: return "AVISO"
            case .info: return "INFO"
            case .debug: return "DEBUG"
            }
        }

        var tone: Tone {
            switch self {
            case .error: return .err
            case .warn: return .warn
            case .info: return .info
            case .debug: return .mute
            }
        }
    }

    let order: Int
    let date: Date?
    let level: Level
    let source: String
    let message: String
    let raw: String
}

struct LogSort: Equatable {
    enum Column: String, CaseIterable {
        case time, level, source, message

        var title: String {
            switch self {
            case .time: return "Hora"
            case .level: return "Nível"
            case .source: return "Origem"
            case .message: return "Evento"
            }
        }
    }

    let column: Column
    let ascending: Bool

    var stored: String { column.rawValue + ":" + (ascending ? "asc" : "desc") }

    init(column: Column, ascending: Bool) {
        self.column = column
        self.ascending = ascending
    }

    init?(stored: String?) {
        let parts = (stored ?? "").split(separator: ":")
        guard parts.count == 2, let column = Column(rawValue: String(parts[0])), parts[1] == "asc" || parts[1] == "desc" else { return nil }
        self.init(column: column, ascending: parts[1] == "asc")
    }

    // 1º toque ordena, 2º inverte, 3º volta à ordem padrão.
    static func next(_ current: LogSort?, _ column: Column) -> LogSort? {
        guard let current, current.column == column else { return LogSort(column: column, ascending: true) }
        return current.ascending ? LogSort(column: column, ascending: false) : nil
    }

    // Sem ordenação escolhida: mais recentes primeiro.
    static func apply(_ sort: LogSort?, to entries: [LogEntry]) -> [LogEntry] {
        guard let sort else { return entries.sorted { $0.order > $1.order } }
        return entries.sorted { a, b in
            let result: ComparisonResult
            switch sort.column {
            case .time: result = a.order == b.order ? .orderedSame : (a.order < b.order ? .orderedAscending : .orderedDescending)
            case .level: result = a.level == b.level ? .orderedSame : (a.level.rawValue < b.level.rawValue ? .orderedAscending : .orderedDescending)
            case .source: result = a.source.localizedStandardCompare(b.source)
            case .message: result = a.message.localizedStandardCompare(b.message)
            }
            if result == .orderedSame { return a.order > b.order }
            return sort.ascending ? result == .orderedAscending : result == .orderedDescending
        }
    }
}

enum LogReader {
    static func parse(_ text: String) -> [LogEntry] {
        let iso = ISO8601DateFormatter()
        iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        var entries: [LogEntry] = []
        for line in text.split(separator: "\n") {
            let raw = String(line)
            var rest = Substring(raw)
            var date: Date?
            var source = "app"
            if rest.hasPrefix("["), let end = rest.firstIndex(of: "]") {
                date = iso.date(from: String(rest[rest.index(after: rest.startIndex)..<end]))
                rest = rest[rest.index(after: end)...].drop { $0 == " " }
            }
            if rest.hasPrefix("["), let end = rest.firstIndex(of: "]") {
                source = String(rest[rest.index(after: rest.startIndex)..<end])
                rest = rest[rest.index(after: end)...].drop { $0 == " " }
            }
            let message = String(rest)
            guard !message.isEmpty else { continue }
            entries.append(LogEntry(order: entries.count, date: date, level: level(message),
                                    source: sourceName(source), message: message, raw: raw))
        }
        return entries
    }

    static func level(_ message: String) -> LogEntry.Level {
        let low = message.lowercased()
        if low.contains("stats {") || low.contains("debug") { return .debug }
        if ["error", "erro ", "failed", "falha", "panicked", "denied"].contains(where: low.contains) { return .error }
        if ["warn", "aviso", "permission-missing"].contains(where: low.contains) { return .warn }
        return .info
    }

    private static func sourceName(_ source: String) -> String {
        if source.hasPrefix("client") { return "Cliente" }
        if source.hasPrefix("host") { return "Host" }
        return source.capitalized
    }

    static func read(maxLines: Int = 600) -> [LogEntry] {
        let folder = StreamLogStore.logDirectoryURL
        var text = ""
        for name in ["macos-session.prev.log", "macos-session.log"] {
            if let data = try? Data(contentsOf: folder.appendingPathComponent(name)) {
                text += String(decoding: data, as: UTF8.self)
            }
        }
        let lines = text.split(separator: "\n")
        return parse(lines.suffix(maxLines).joined(separator: "\n"))
    }
}

private final class LogRowView: NSTableRowView {
    override func drawBackground(in dirtyRect: NSRect) {
        super.drawBackground(in: dirtyRect)
        Theme.line.color.setFill()
        NSRect(x: 0, y: bounds.height - 1, width: bounds.width, height: 1).fill()
    }
}

final class LogsPage: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    static let sortKey = "ui.logSort"

    let view = FlippedView(frame: .zero)
    // Cartões acima da tabela (ex.: permissão pendente), preenchidos por quem usa a página.
    let header = FlippedView(frame: .zero)
    private let backdrop = FlippedView(frame: .zero)
    private let diagnostics: Diagnostics
    private let defaults: UserDefaults
    private let filters = Segmented(["Todos", "Info", "Avisos", "Erros", "Debug"])
    private let debugSwitch = Switch("Modo Debug")
    private let debugLabel = UI.label("Modo Debug")
    private let folderButton = Btn("Abrir pasta", .normal, .small, symbol: "folder")
    private let exportButton = Btn("Exportar .log", .normal, .small, symbol: "square.and.arrow.up")
    private let table = NSTableView(frame: .zero)
    private let tableScroll = NSScrollView(frame: .zero)
    private let tableCard = UI.card(.zero)
    private var entries: [LogEntry] = []
    private(set) var visible: [LogEntry] = []
    private(set) var sort: LogSort?
    private var samples: [Bool] = []
    var onDebugChange: ((Bool) -> Void)?

    private let timeFormat: DateFormatter = {
        let formatter = DateFormatter()
        formatter.dateFormat = "HH:mm:ss.S"
        return formatter
    }()

    init(diagnostics: Diagnostics, defaults: UserDefaults = .standard) {
        self.diagnostics = diagnostics
        self.defaults = defaults
        super.init()
        sort = LogSort(stored: defaults.string(forKey: Self.sortKey))
        filters.selectedSegment = 0
        filters.onChange = { [weak self] _ in self?.apply() }
        debugSwitch.target = self
        debugSwitch.action = #selector(toggleDebug)
        folderButton.target = diagnostics
        folderButton.action = #selector(Diagnostics.openLogsFolder)
        exportButton.target = self
        exportButton.action = #selector(export)

        let run = Btn("Rodar diagnóstico", .primary, .small, symbol: "chart.line.uptrend.xyaxis",
                      target: diagnostics, action: #selector(Diagnostics.start))
        run.toolTip = diagnostics.button.toolTip
        diagnostics.button = run
        diagnostics.onReport = { [weak self] data in self?.showResults(data) }

        for column in LogSort.Column.allCases {
            let item = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(column.rawValue))
            item.minWidth = 60
            item.width = column == .time ? 92 : (column == .level ? 70 : (column == .source ? 90 : 320))
            item.resizingMask = column == .message ? .autoresizingMask : []
            table.addTableColumn(item)
        }
        table.dataSource = self
        table.delegate = self
        table.rowHeight = 24
        table.style = .fullWidth
        table.backgroundColor = Theme.panel.color
        table.gridStyleMask = []
        table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        table.allowsMultipleSelection = true
        table.setAccessibilityLabel("Logs de sessão")
        tableScroll.documentView = table
        tableScroll.hasVerticalScroller = true
        tableScroll.autohidesScrollers = true
        tableScroll.drawsBackground = false

        view.addSubview(backdrop)
        for item in [header, filters, debugLabel, debugSwitch, folderButton, exportButton, tableCard, tableScroll, diagnostics.button] as [NSView] {
            view.addSubview(item)
        }
        updateHeaders()
    }

    var debugEnabled: Bool {
        get { debugSwitch.state == .on }
        set { debugSwitch.state = newValue ? .on : .off }
    }

    @objc private func toggleDebug() { onDebugChange?(debugEnabled) }

    func reload() {
        let fresh = LogReader.read()
        guard fresh != entries else { return }
        entries = fresh
        apply()
    }

    private func apply() {
        let wanted: LogEntry.Level? = [nil, .info, .warn, .error, .debug][max(0, min(4, filters.selectedSegment))]
        visible = LogSort.apply(sort, to: entries.filter { wanted == nil || $0.level == wanted })
        table.reloadData()
    }

    private func updateHeaders() {
        for column in table.tableColumns {
            guard let key = LogSort.Column(rawValue: column.identifier.rawValue) else { continue }
            let mark = sort?.column == key ? (sort!.ascending ? "▲" : "▼") : "↕"
            column.title = key.title + " " + mark
            column.headerCell.setAccessibilityLabel(key.title + (sort?.column == key
                ? (sort!.ascending ? ", ordem crescente" : ", ordem decrescente") : ", ordem padrão"))
        }
    }

    func tableView(_ tableView: NSTableView, didClick tableColumn: NSTableColumn) {
        guard let column = LogSort.Column(rawValue: tableColumn.identifier.rawValue) else { return }
        sort = LogSort.next(sort, column)
        if let sort { defaults.set(sort.stored, forKey: Self.sortKey) } else { defaults.removeObject(forKey: Self.sortKey) }
        updateHeaders()
        tableView.headerView?.needsDisplay = true
        apply()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { visible.count }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? { LogRowView() }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard let tableColumn, visible.indices.contains(row),
              let column = LogSort.Column(rawValue: tableColumn.identifier.rawValue) else { return nil }
        let entry = visible[row]
        let cell = NSTableCellView()
        let label = UI.label("", 12)
        switch column {
        case .time:
            label.stringValue = entry.date.map(timeFormat.string) ?? "—"
            label.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        case .level:
            label.stringValue = entry.level.title
            label.font = UI.font(10.5, .bold)
            label.textColor = entry.level.tone.token.color
        case .source:
            label.stringValue = entry.source
        case .message:
            label.stringValue = entry.message
            label.toolTip = entry.message
        }
        label.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(label)
        cell.textField = label
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 4),
            label.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -2),
            label.centerYAnchor.constraint(equalTo: cell.centerYAnchor)
        ])
        return cell
    }

    var exportText: String {
        visible.sorted { $0.order < $1.order }.map { StreamLogStore.redact($0.raw) }.joined(separator: "\n") + "\n"
    }

    @objc func export() {
        guard let window = view.window else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [UTType(filenameExtension: "log") ?? .plainText]
        panel.nameFieldStringValue = "Stream-sessao.log"
        panel.beginSheetModal(for: window) { [weak self] choice in
            guard let self, choice == .OK, let url = panel.url else { return }
            do {
                try self.exportText.write(to: url, atomically: true, encoding: .utf8)
                Toast.show("Log exportado.", in: window)
            } catch {
                Toast.show("Não foi possível salvar o log.", in: window)
            }
        }
    }

    private func showResults(_ data: Data) {
        guard let report = try? JSONDecoder().decode(NetworkReport.self, from: data) else { return }
        samples = report.samples.map { $0.drop_pct <= 5 }
        layout(width: view.bounds.width, height: visibleHeight)
    }

    private var visibleHeight: CGFloat = 688

    func layout(width: CGFloat, height: CGFloat) {
        visibleHeight = height
        backdrop.subviews.forEach { $0.removeFromSuperview() }
        let x: CGFloat = 16
        let w = width - 32
        var y = 16 + header.frame.height

        let filterW = min(330, w - 8)
        filters.frame = NSRect(x: x, y: y, width: filterW, height: 30)
        var right = x + w
        let labelW = UI.width("Modo Debug", UI.font(13)) + 6
        let toolsW = exportButton.intrinsicContentSize.width + folderButton.intrinsicContentSize.width + labelW + 58
        let narrow = filterW + 12 + toolsW > w
        let toolsY = narrow ? y + 38 : y + 2
        for button in [exportButton, folderButton] {
            let size = button.intrinsicContentSize
            right -= size.width
            button.frame = NSRect(x: right, y: toolsY, width: size.width, height: 26)
            right -= 8
        }
        right -= 36
        debugSwitch.frame = NSRect(x: right, y: toolsY + 3, width: 36, height: 21)
        debugLabel.frame = NSRect(x: right - labelW - 6, y: toolsY + 5, width: labelW, height: 17)
        y += narrow ? 72 : 38

        let privacy = UI.label("🔒 Senhas, PINs e clipboard redigidos automaticamente", 11.5, .regular, Theme.muted.color)
        privacy.frame = NSRect(x: x, y: y, width: w, height: 16)
        backdrop.addSubview(privacy)
        y += 24

        let diagH: CGFloat = 112
        let tableH = max(180, min(360, height - y - diagH - 30))
        tableCard.frame = NSRect(x: x, y: y, width: w, height: tableH)
        tableScroll.frame = tableCard.frame.insetBy(dx: 9, dy: 4)
        table.sizeLastColumnToFit()
        y += tableH + 10

        backdrop.addSubview(UI.card(NSRect(x: x, y: y, width: w, height: diagH)))
        let title = UI.label("Diagnóstico Sintético (20 cenários)", 13, .semibold)
        title.frame = NSRect(x: x + 13, y: y + 15, width: w - 200, height: 17)
        backdrop.addSubview(title)
        let runW = diagnostics.button.intrinsicContentSize.width
        diagnostics.button.frame = NSRect(x: x + w - 13 - runW, y: y + 10, width: runW, height: 26)
        let cellW = (w - 26 - 9 * 3) / 10
        for index in 0..<20 {
            let color: NSColor = samples.indices.contains(index)
                ? (samples[index] ? Theme.ok.color : Theme.warn.color) : Theme.panel2.color
            backdrop.addSubview(Surface(frame: NSRect(x: x + 13 + CGFloat(index % 10) * (cellW + 3),
                                                      y: y + 46 + CGFloat(index / 10) * 18, width: cellW, height: 15),
                                        fill: color, radius: 2))
        }
        let good = samples.filter { $0 }.count
        let footnote = UI.label(samples.isEmpty
            ? "Simula 20 condições de rede e monta um relatório local, sem enviar nada."
            : "\(good)/\(samples.count) dentro da meta · verde = ok, âmbar = degradado", 11.5, .regular, Theme.muted.color)
        footnote.frame = NSRect(x: x + 13, y: y + 86, width: w - 26, height: 16)
        backdrop.addSubview(footnote)
        y += diagH + 16

        view.setFrameSize(NSSize(width: width, height: max(height, y)))
        backdrop.frame = view.bounds
        // O fundo não pode cobrir os controles persistentes.
        view.addSubview(backdrop, positioned: .below, relativeTo: nil)
    }
}
