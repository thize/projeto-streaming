import Cocoa

// Moldura da janela: barra lateral de 212 pt e barra superior de 52 pt.
enum AppSection: Int, CaseIterable {
    case client, host, session, settings, logs

    var title: String {
        switch self {
        case .client: return "Cliente"
        case .host: return "Este Mac"
        case .session: return "Sessão"
        case .settings: return "Configurações"
        case .logs: return "Logs & Diagnóstico"
        }
    }

    var symbol: String {
        switch self {
        case .client: return "display"
        case .host: return "shield"
        case .session: return "play"
        case .settings: return "gearshape"
        case .logs: return "terminal"
        }
    }
}

enum Layout {
    static let window = NSSize(width: 1120, height: 740)
    static let minimum = NSSize(width: 900, height: 620)
    static let sidebar: CGFloat = 212
    static let topBar: CGFloat = 52
    static var body: NSSize { NSSize(width: window.width - sidebar, height: window.height - topBar) }
}

// Fundo da janela: canvas com um brilho discreto do accent no canto inferior esquerdo.
final class ShellView: FlippedView {
    var onResize: (() -> Void)?
    var onAppearance: (() -> Void)?

    override func draw(_ dirtyRect: NSRect) {
        Theme.canvas.color.setFill()
        bounds.fill()
        guard let context = NSGraphicsContext.current?.cgContext,
              let gradient = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(),
                                        colors: [Theme.accent.alpha(0.09).cgColor, Theme.accent.alpha(0).cgColor] as CFArray,
                                        locations: [0, 1]) else { return }
        context.saveGState()
        context.translateBy(x: 0, y: bounds.height)
        context.scaleBy(x: 1, y: 320.0 / 420.0)
        context.drawRadialGradient(gradient, startCenter: .zero, startRadius: 0, endCenter: .zero, endRadius: 420, options: [])
        context.restoreGState()
    }

    override func resizeSubviews(withOldSize oldSize: NSSize) {
        super.resizeSubviews(withOldSize: oldSize)
        onResize?()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
        onAppearance?()
    }
}

enum AppIcon {
    // macOS puts a transparent icon inside a grey tile and returns that from applicationIconImage.
    // At these sizes the tile leaves the monitor too small, so read the artwork from the bundle.
    static var artwork: NSImage? {
        Bundle.main.url(forResource: "Stream", withExtension: "icns").flatMap(NSImage.init(contentsOf:))
            ?? NSApp.applicationIconImage?.copy() as? NSImage
    }
}

final class Sidebar: FlippedView {
    private let background = Surface(frame: .zero, fill: Theme.panel.alpha(0.86))
    private let edge = Surface(frame: .zero, fill: Theme.line.color)
    private let dot = Surface(frame: NSRect(x: 0, y: 0, width: 7, height: 7), radius: 3.5)
    private let alertDot = Surface(frame: NSRect(x: 0, y: 0, width: 7, height: 7), radius: 3.5)
    private(set) var buttons: [Btn] = []
    var onSelect: ((AppSection) -> Void)?

    init(version: String) {
        super.init(frame: .zero)
        addSubview(background)
        addSubview(edge)
        // O topo fica livre para os botões da janela.
        let logo = NSImageView(frame: NSRect(x: 16, y: 44, width: 30, height: 30))
        logo.image = AppIcon.artwork
        addSubview(logo)
        let name = UI.label("Stream", 13, .bold)
        name.frame = NSRect(x: 53, y: 43, width: 150, height: 17)
        addSubview(name)
        let subtitle = UI.label("Este Mac · \(version)", 11, .regular, Theme.muted.color)
        subtitle.frame = NSRect(x: 53, y: 60, width: 150, height: 15)
        addSubview(subtitle)
        for section in AppSection.allCases {
            let button = Btn(section.title, .nav, .regular, symbol: section.symbol, onClick: { [weak self] in
                self?.onSelect?(section)
            })
            button.setAccessibilityLabel(section.title)
            button.frame = NSRect(x: 10, y: 88 + CGFloat(section.rawValue) * 37, width: Layout.sidebar - 20, height: 35)
            buttons.append(button)
            addSubview(button)
        }
        for view in [dot, alertDot] {
            view.isHidden = true
            addSubview(view)
        }
    }
    required init?(coder: NSCoder) { nil }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        background.frame = bounds
        edge.frame = NSRect(x: newSize.width - 1, y: 0, width: 1, height: newSize.height)
    }

    // `session` marca uma sessão ativa; `host` avisa permissão, erro ou PIN pendente.
    func update(selected: AppSection, session: Tone?, host: Tone?) {
        for (index, button) in buttons.enumerated() { button.selected = index == selected.rawValue }
        for (view, section, tone) in [(dot, AppSection.session, session), (alertDot, AppSection.host, host)] {
            view.isHidden = tone == nil
            view.fill = tone?.token.color
            view.frame.origin = NSPoint(x: Layout.sidebar - 28, y: buttons[section.rawValue].frame.midY - 3.5)
        }
    }
}

final class TopBar: FlippedView {
    private let background = Surface(frame: .zero, fill: Theme.panel.color)
    private let edge = Surface(frame: .zero, fill: Theme.line.color)
    private let separator = Surface(frame: .zero, fill: Theme.line.color)
    let title = UI.label("", 15, .bold)
    private let pill: NSView
    private let pause: NSView
    let search: Btn
    let theme: Btn

    init(pill: NSView, pause: NSView, search: Btn, theme: Btn) {
        self.pill = pill
        self.pause = pause
        self.search = search
        self.theme = theme
        super.init(frame: .zero)
        for view in [background, edge, title, pill, pause, separator, search, theme] { addSubview(view) }
    }
    required init?(coder: NSCoder) { nil }

    // Posições contadas da direita: nada muda de lugar quando um estado muda.
    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        let width = newSize.width
        background.frame = bounds
        edge.frame = NSRect(x: 0, y: newSize.height - 1, width: width, height: 1)
        theme.frame = NSRect(x: width - 42, y: 12, width: 28, height: 28)
        search.frame = NSRect(x: width - 78, y: 12, width: 28, height: 28)
        separator.frame = NSRect(x: width - 87, y: 17, width: 1, height: 18)
        pause.frame = NSRect(x: width - 123, y: 12, width: 28, height: 28)
        pill.frame = NSRect(x: width - 331, y: 14, width: 200, height: 24)
        title.frame = NSRect(x: 14, y: 16, width: max(80, width - 355), height: 20)
    }
}
