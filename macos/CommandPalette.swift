import Cocoa

// Busca global (⌘K ou /): computadores, aparelhos, ajustes, permissões, ações e abas.
struct PaletteItem {
    let group: String
    let title: String
    let symbol: String
    var subtitle = ""
    var keywords = ""
    let run: () -> Void
}

final class CommandPalette: FlippedView, NSTextFieldDelegate {
    private let items: [PaletteItem]
    private(set) var matches: [PaletteItem] = []
    private(set) var selection = 0
    let query = NSTextField(frame: .zero)
    private let box = Surface(frame: .zero, fill: Theme.panel.color, border: Theme.line.color, radius: 12)
    private let divider = Surface(frame: .zero, fill: Theme.line.color)
    private let scroll = NSScrollView(frame: .zero)
    private let list = FlippedView(frame: .zero)
    private var rows: [PaletteRow] = []
    var onClose: (() -> Void)?

    init(items: [PaletteItem], frame: NSRect) {
        self.items = items
        super.init(frame: frame)
        autoresizingMask = [.width, .height]
        wantsLayer = true
        box.shadow = NSShadow()
        box.layer?.shadowOpacity = 0.45
        box.layer?.shadowRadius = 30
        box.layer?.shadowOffset = CGSize(width: 0, height: -18)
        addSubview(box)
        let glass = UI.icon("magnifyingglass", 13, Theme.muted.color, frame: NSRect(x: 14, y: 16, width: 16, height: 16))
        box.addSubview(glass)
        query.isBordered = false
        query.drawsBackground = false
        query.focusRingType = .none
        query.font = UI.font(15)
        query.textColor = Theme.text.color
        query.placeholderString = "Buscar computadores, ajustes, ações…"
        query.setAccessibilityLabel("Buscar em tudo")
        query.delegate = self
        box.addSubview(query)
        box.addSubview(Chip("esc", .code))
        box.addSubview(divider)
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.documentView = list
        box.addSubview(scroll)
        filter()
    }
    required init?(coder: NSCoder) { nil }

    override func draw(_ dirtyRect: NSRect) {
        NSColor(srgbRed: 5 / 255, green: 6 / 255, blue: 9 / 255, alpha: 0.45).setFill()
        bounds.fill(using: .sourceOver)
    }

    override func mouseDown(with event: NSEvent) {
        if !box.frame.contains(convert(event.locationInWindow, from: nil)) { onClose?() }
    }

    static func fold(_ text: String) -> String {
        text.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: Locale(identifier: "pt_BR"))
    }

    static func matching(_ items: [PaletteItem], _ query: String) -> [PaletteItem] {
        let words = fold(query).split(separator: " ")
        return items.filter { item in
            let haystack = fold(item.title + " " + item.keywords + " " + item.group + " " + item.subtitle)
            return words.allSatisfy { haystack.contains($0) }
        }
    }

    private func filter() {
        matches = Self.matching(items, query.stringValue)
        selection = 0
        arrange()
    }

    override func resizeSubviews(withOldSize oldSize: NSSize) {
        super.resizeSubviews(withOldSize: oldSize)
        arrange()
    }

    private func arrange() {
        let width = min(560, bounds.width - 32)
        list.subviews.forEach { $0.removeFromSuperview() }
        rows = []
        var y: CGFloat = 6
        var group = ""
        for (index, item) in matches.enumerated() {
            if item.group != group {
                group = item.group
                let header = UI.sectionHeader(group)
                header.frame = NSRect(x: 16, y: y + 6, width: width - 32, height: 15)
                list.addSubview(header)
                y += 24
            }
            let row = PaletteRow(item: item) { [weak self] in self?.run(index) }
            row.selected = index == selection
            row.frame = NSRect(x: 6, y: y, width: width - 12, height: 32)
            rows.append(row)
            list.addSubview(row)
            y += 33
        }
        if matches.isEmpty {
            let empty = UI.label("Nada encontrado.", 13, .regular, Theme.muted.color)
            empty.frame = NSRect(x: 16, y: y + 6, width: width - 32, height: 18)
            list.addSubview(empty)
            y += 32
        }
        y += 6
        list.frame = NSRect(x: 0, y: 0, width: width, height: y)
        let listH = min(420, min(y, bounds.height - 64 - 16 - 49))
        box.frame = NSRect(x: floor((bounds.width - width) / 2), y: 64, width: width, height: 49 + listH)
        query.frame = NSRect(x: 40, y: 13, width: width - 96, height: 22)
        box.subviews.compactMap { $0 as? Chip }.first?.setFrameOrigin(NSPoint(x: width - 46, y: 16))
        divider.frame = NSRect(x: 0, y: 48, width: width, height: 1)
        scroll.frame = NSRect(x: 0, y: 49, width: width, height: listH)
    }

    private func select(_ index: Int) {
        guard !matches.isEmpty else { return }
        selection = (index + matches.count) % matches.count
        for (i, row) in rows.enumerated() { row.selected = i == selection }
        if rows.indices.contains(selection) { rows[selection].scrollToVisible(rows[selection].bounds.insetBy(dx: 0, dy: -24)) }
    }

    func run(_ index: Int) {
        guard matches.indices.contains(index) else { return }
        let item = matches[index]
        onClose?()
        item.run()
    }

    func controlTextDidChange(_ notification: Notification) { filter() }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        switch command {
        case #selector(NSResponder.moveDown(_:)): select(selection + 1)
        case #selector(NSResponder.moveUp(_:)): select(selection - 1)
        case #selector(NSResponder.insertNewline(_:)): run(selection)
        case #selector(NSResponder.cancelOperation(_:)): onClose?()
        default: return false
        }
        return true
    }
}

final class PaletteRow: Btn {
    private var subtitle = ""

    convenience init(item: PaletteItem, onClick: @escaping () -> Void) {
        self.init(item.title, .category, .regular, symbol: item.symbol, onClick: onClick)
        subtitle = item.subtitle
    }

    override func draw(_ dirtyRect: NSRect) {
        if selected {
            Theme.accent.alpha(0.2).setFill()
            NSBezierPath(roundedRect: bounds, xRadius: 7, yRadius: 7).fill()
        }
        if let glyph = symbolName.flatMap({ UI.symbol($0, 12, Theme.text.color) }) {
            glyph.draw(in: NSRect(x: 10 + (16 - glyph.size.width) / 2, y: (bounds.height - glyph.size.height) / 2,
                                  width: glyph.size.width, height: glyph.size.height),
                       from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        }
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        let subWidth = min(bounds.width * 0.45, UI.width(subtitle, UI.font(12)) + 2)
        (title as NSString).draw(in: NSRect(x: 36, y: 8, width: bounds.width - 56 - subWidth, height: 17), withAttributes: [
            .font: UI.font(13), .foregroundColor: Theme.text.color, .paragraphStyle: style])
        (subtitle as NSString).draw(in: NSRect(x: bounds.width - 10 - subWidth, y: 9, width: subWidth, height: 16), withAttributes: [
            .font: UI.font(12), .foregroundColor: Theme.muted.color, .paragraphStyle: style])
    }
}
