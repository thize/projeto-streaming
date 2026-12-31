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

    /// Monochrome monitor for the menu bar. Same shapes as Android's stream_monochrome.xml.
    static var menuBar: NSImage {
        let image = NSImage(size: NSSize(width: 18, height: 18), flipped: true) { rect in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
            // The artwork spans x 63…1135 and y 107…1150. It fills the whole height.
            let scale = rect.height / 1043
            context.translateBy(x: rect.midX - 599 * scale, y: -107 * scale)
            context.scaleBy(x: scale, y: scale)
            context.setFillColor(.black)
            context.setStrokeColor(.black)
            context.setLineCap(.round)

            let body = CGMutablePath()
            body.move(to: p(78, 709))
            for (control, end) in [(p(95, 471), p(188, 264)), (p(238, 143), p(400, 131)), (p(642, 106), p(867, 112)),
                                   (p(1028, 117), p(1064, 280)), (p(1130, 535), p(1132, 801)), (p(1135, 940), p(1010, 974))] {
                body.addQuadCurve(to: end, control: control)
            }
            body.addLine(to: p(1032, 1050))
            body.addQuadCurve(to: p(968, 1118), control: p(1045, 1114))
            body.addLine(to: p(408, 1150))
            body.addQuadCurve(to: p(277, 1116), control: p(334, 1151))
            body.addLine(to: p(216, 1084))
            body.addQuadCurve(to: p(197, 1002), control: p(177, 1062))
            body.addLine(to: p(212, 961))
            body.addQuadCurve(to: p(78, 709), control: p(63, 885))
            body.closeSubpath()
            // Screen, with the notch where the cursor sits.
            body.move(to: p(326, 535))
            for (control, end) in [(p(332, 287), p(474, 271)), (p(694, 236), p(860, 243)), (p(984, 247), p(981, 581))] {
                body.addQuadCurve(to: end, control: control)
            }
            body.addLine(to: p(1024, 608))
            body.addQuadCurve(to: p(1022, 766), control: p(1116, 677))
            body.addLine(to: p(1038, 785))
            body.addCurve(to: p(902, 876), control1: p(1103, 869), control2: p(997, 972))
            body.addLine(to: p(887, 861))
            body.addQuadCurve(to: p(741, 754), control: p(769, 951))
            body.addQuadCurve(to: p(457, 767), control: p(574, 773))
            body.addQuadCurve(to: p(326, 535), control: p(311, 767))
            body.closeSubpath()
            body.addEllipse(in: CGRect(x: 681, y: 845, width: 90, height: 90))
            context.addPath(body)
            context.fillPath(using: .evenOdd)

            let cursor = CGMutablePath()
            cursor.move(to: p(774, 621))
            cursor.addQuadCurve(to: p(824, 587), control: p(767, 561))
            cursor.addLine(to: p(985, 684))
            cursor.addQuadCurve(to: p(979, 732), control: p(1020, 712))
            cursor.addLine(to: p(942, 748))
            cursor.addLine(to: p(997, 814))
            cursor.addCurve(to: p(943, 853), control1: p(1028, 855), control2: p(978, 892))
            cursor.addLine(to: p(887, 787))
            cursor.addLine(to: p(856, 823))
            cursor.addQuadCurve(to: p(812, 806), control: p(822, 851))
            cursor.closeSubpath()
            context.addPath(cursor)
            context.fillPath()

            context.setLineWidth(64)
            context.move(to: p(498, 516))
            context.addCurve(to: p(621, 504), control1: p(521, 438), control2: p(595, 440))
            context.move(to: p(763, 496))
            context.addCurve(to: p(882, 483), control1: p(787, 419), control2: p(858, 422))
            context.strokePath()

            // Speaker slots are holes in the body.
            context.setBlendMode(.clear)
            context.setLineWidth(46)
            context.move(to: p(380, 871))
            context.addLine(to: p(522, 864))
            context.move(to: p(385, 931))
            context.addLine(to: p(527, 924))
            context.strokePath()
            return true
        }
        image.isTemplate = true
        return image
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
