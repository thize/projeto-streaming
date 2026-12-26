import Cocoa

// Tokens e componentes da interface (UI 1 · Obsidian Native), compartilhados entre
// Cliente e Host. Cores sempre dinâmicas (claro/escuro).
struct ThemeToken {
    let light: UInt32
    let dark: UInt32

    static func rgb(_ hex: UInt32) -> (CGFloat, CGFloat, CGFloat) {
        (CGFloat((hex >> 16) & 0xff) / 255, CGFloat((hex >> 8) & 0xff) / 255, CGFloat(hex & 0xff) / 255)
    }

    static func isDark(_ appearance: NSAppearance) -> Bool {
        appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    }

    var color: NSColor { alpha(1) }

    func alpha(_ value: CGFloat) -> NSColor {
        let token = self
        return NSColor(name: nil) { appearance in
            let c = Self.rgb(Self.isDark(appearance) ? token.dark : token.light)
            return NSColor(srgbRed: c.0, green: c.1, blue: c.2, alpha: value)
        }
    }

    // Mistura opaca: `share` é a fração deste token, o resto vem de `other`.
    func mix(_ other: ThemeToken, _ share: CGFloat) -> NSColor {
        let token = self
        return NSColor(name: nil) { appearance in
            let dark = Self.isDark(appearance)
            let a = Self.rgb(dark ? token.dark : token.light)
            let b = Self.rgb(dark ? other.dark : other.light)
            return NSColor(srgbRed: a.0 * share + b.0 * (1 - share),
                           green: a.1 * share + b.1 * (1 - share),
                           blue: a.2 * share + b.2 * (1 - share), alpha: 1)
        }
    }
}

enum Theme {
    static let canvas = ThemeToken(light: 0xf0f0f4, dark: 0x17181d)
    static let panel = ThemeToken(light: 0xfbfbfd, dark: 0x202127)
    static let panel2 = ThemeToken(light: 0xf0f0f4, dark: 0x2b2d35)
    static let field = ThemeToken(light: 0xffffff, dark: 0x17181d)
    static let line = ThemeToken(light: 0xdbdce3, dark: 0x3a3c47)
    static let text = ThemeToken(light: 0x1a1b21, dark: 0xf0f0f4)
    static let muted = ThemeToken(light: 0x5f616d, dark: 0x9b9da9)
    static let accent = ThemeToken(light: 0xc2410c, dark: 0xff6a3d)
    static let onAccent = ThemeToken(light: 0xffffff, dark: 0x1e0a02)
    static let ok = ThemeToken(light: 0x127a48, dark: 0x3fd68b)
    static let warn = ThemeToken(light: 0x925b00, dark: 0xf7b541)
    static let err = ThemeToken(light: 0xc62a35, dark: 0xff6b70)
    static let info = ThemeToken(light: 0x1c6ec4, dark: 0x6fb4ff)

    static let radius: CGFloat = 11
    static let radiusSmall: CGFloat = 7
}

enum Tone {
    case ok, warn, err, info, mute

    var token: ThemeToken {
        switch self {
        case .ok: return Theme.ok
        case .warn: return Theme.warn
        case .err: return Theme.err
        case .info: return Theme.info
        case .mute: return Theme.muted
        }
    }
}

enum UI {
    static func font(_ size: CGFloat, _ weight: NSFont.Weight = .regular) -> NSFont {
        .systemFont(ofSize: size, weight: weight)
    }

    static func mono(_ size: CGFloat, _ weight: NSFont.Weight = .regular) -> NSFont {
        .monospacedSystemFont(ofSize: size, weight: weight)
    }

    static func lineHeight(_ font: NSFont) -> CGFloat {
        ceil(NSLayoutManager().defaultLineHeight(for: font))
    }

    static func width(_ text: String, _ font: NSFont) -> CGFloat {
        ceil((text as NSString).size(withAttributes: [.font: font]).width)
    }

    // Medida pelo próprio campo de texto, para nenhuma linha ficar cortada.
    private static let sizer = NSTextField(wrappingLabelWithString: "")

    static func height(_ text: String, _ font: NSFont, width: CGFloat) -> CGFloat {
        guard !text.isEmpty, width > 8 else { return 0 }
        sizer.font = font
        sizer.stringValue = text
        let size = sizer.cell?.cellSize(forBounds: NSRect(x: 0, y: 0, width: width, height: 4000)) ?? .zero
        return max(lineHeight(font), ceil(size.height)) + 1
    }

    static func label(_ text: String, _ size: CGFloat = 13, _ weight: NSFont.Weight = .regular,
                      _ color: NSColor? = nil) -> NSTextField {
        let field = NSTextField(labelWithString: text)
        field.font = font(size, weight)
        field.textColor = color ?? Theme.text.color
        field.lineBreakMode = .byTruncatingTail
        return field
    }

    static func wrapping(_ text: String, _ size: CGFloat = 13, _ weight: NSFont.Weight = .regular,
                         _ color: NSColor? = nil) -> NSTextField {
        let field = NSTextField(wrappingLabelWithString: text)
        field.font = font(size, weight)
        field.textColor = color ?? Theme.text.color
        field.isSelectable = false
        return field
    }

    static func symbol(_ name: String, _ size: CGFloat, _ color: NSColor, _ weight: NSFont.Weight = .regular) -> NSImage? {
        let config = NSImage.SymbolConfiguration(pointSize: size, weight: weight)
            .applying(NSImage.SymbolConfiguration(paletteColors: [color]))
        return NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(config)
    }

    static func icon(_ name: String, _ size: CGFloat, _ color: NSColor, frame: NSRect,
                     _ weight: NSFont.Weight = .regular) -> NSImageView {
        let view = NSImageView(frame: frame)
        view.image = symbol(name, size, color, weight)
        view.imageScaling = .scaleProportionallyDown
        view.setAccessibilityElement(false)
        return view
    }

    static func line(_ frame: NSRect) -> Surface {
        Surface(frame: frame, fill: Theme.line.color)
    }

    static func card(_ frame: NSRect) -> Surface {
        Surface(frame: frame, fill: Theme.panel.color, border: Theme.line.color, radius: Theme.radius)
    }

    static func sectionHeader(_ text: String) -> NSTextField {
        let field = label("", 11.5, .semibold, Theme.muted.color)
        field.attributedStringValue = NSAttributedString(string: text.uppercased(), attributes: [
            .font: font(11.5, .semibold), .foregroundColor: Theme.muted.color, .kern: 0.6])
        return field
    }
}

class FlippedView: NSView {
    override var isFlipped: Bool { true }
}

final class Surface: FlippedView {
    var fill: NSColor? { didSet { needsDisplay = true } }
    var border: NSColor? { didSet { needsDisplay = true } }
    var radius: CGFloat { didSet { needsDisplay = true } }
    var onClick: (() -> Void)?

    init(frame: NSRect, fill: NSColor? = nil, border: NSColor? = nil, radius: CGFloat = 0) {
        self.fill = fill
        self.border = border
        self.radius = radius
        super.init(frame: frame)
        wantsLayer = true
    }
    required init?(coder: NSCoder) { nil }
    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        guard let layer else { return }
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer.backgroundColor = fill?.cgColor
            layer.cornerRadius = radius
            layer.borderColor = border?.cgColor
            layer.borderWidth = border == nil ? 0 : 1
        }
    }
    override func mouseDown(with event: NSEvent) {
        if let onClick { onClick() } else { super.mouseDown(with: event) }
    }
}

// Botão desenhado conforme o protótipo. A largura reserva todos os rótulos em
// `reserve`, para o botão não mudar de lugar quando o texto troca.
class Btn: NSButton {
    enum Kind { case normal, primary, ghost, danger, link, icon, nav, category, chip, segment, pill }
    enum Size { case regular, small, large }

    var kind: Kind = .normal { didSet { needsDisplay = true } }
    var sizeClass: Size = .regular
    var symbolName: String? { didSet { needsDisplay = true } }
    var symbolColor: NSColor? { didSet { needsDisplay = true } }
    var tone: Tone? { didSet { needsDisplay = true } }
    var selected = false { didSet { needsDisplay = true; setAccessibilityValue(selected ? "selecionado" : "") } }
    var iconOnly = false
    var symbolSize: CGFloat?
    var reserve: [String] = []
    var onClick: (() -> Void)?
    private(set) var hovered = false
    private var tracking: NSTrackingArea?

    init(_ title: String, _ kind: Kind = .normal, _ size: Size = .regular, symbol: String? = nil,
         target: AnyObject? = nil, action: Selector? = nil, onClick: (() -> Void)? = nil) {
        super.init(frame: .zero)
        self.title = title
        self.kind = kind
        self.sizeClass = size
        self.symbolName = symbol
        self.onClick = onClick
        isBordered = false
        setButtonType(.momentaryPushIn)
        if onClick != nil {
            self.target = self
            self.action = #selector(fire)
        } else {
            self.target = target
            self.action = action
        }
    }
    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }

    override var title: String { didSet { needsDisplay = true; invalidateIntrinsicContentSize() } }
    override var state: NSControl.StateValue { didSet { needsDisplay = true } }

    @objc private func fire() { onClick?() }

    static func icon(_ symbol: String, _ label: String, size: CGFloat = 15,
                     target: AnyObject? = nil, action: Selector? = nil, onClick: (() -> Void)? = nil) -> Btn {
        let button = Btn(label, .icon, .regular, symbol: symbol, target: target, action: action, onClick: onClick)
        button.iconOnly = true
        button.symbolSize = size
        button.toolTip = label
        button.setAccessibilityLabel(label)
        return button
    }

    var labelFont: NSFont {
        if kind == .nav { return UI.font(13, .semibold) }
        if kind == .category { return UI.font(13) }
        let size: CGFloat = sizeClass == .small ? 12 : (sizeClass == .large ? 14 : 13)
        return UI.font(size, kind == .primary ? .semibold : .medium)
    }

    var controlHeight: CGFloat {
        switch sizeClass {
        case .small: return 26
        case .regular: return 30
        case .large: return 42
        }
    }

    override var intrinsicContentSize: NSSize {
        if iconOnly { return NSSize(width: 28, height: 28) }
        let longest = ([title] + reserve).map { UI.width($0, labelFont) }.max() ?? 0
        let pad: CGFloat = sizeClass == .large ? 36 : 24
        return NSSize(width: longest + pad + (symbolName == nil ? 0 : 20), height: controlHeight)
    }

    override var fittingSize: NSSize { intrinsicContentSize }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) { hovered = true; needsDisplay = true }
    override func mouseExited(with event: NSEvent) { hovered = false; needsDisplay = true }

    private var cornerRadius: CGFloat {
        switch kind {
        case .nav: return 8
        case .category: return 7
        case .segment: return 7
        case .pill: return bounds.height / 2
        default: return Theme.radiusSmall
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        var fill: NSColor?
        var stroke: NSColor?
        var ink = Theme.text.color
        let over = hovered && isEnabled
        switch kind {
        case .normal:
            fill = Theme.panel2.color
            stroke = over ? Theme.muted.alpha(0.7) : Theme.line.color
        case .primary:
            fill = over ? Theme.accent.mix(Theme.text, 0.9) : Theme.accent.color
            ink = Theme.onAccent.color
        case .ghost:
            fill = over ? Theme.text.alpha(0.07) : nil
            stroke = Theme.line.color
        case .danger:
            fill = over ? Theme.err.alpha(0.12) : Theme.panel2.color
            stroke = Theme.err.alpha(0.4)
            ink = Theme.err.color
        case .link:
            ink = over ? Theme.text.color : Theme.muted.color
        case .icon:
            fill = over ? Theme.text.alpha(0.08) : nil
            ink = over ? Theme.text.color : Theme.muted.color
        case .nav:
            fill = selected ? Theme.accent.alpha(0.18) : (over ? Theme.text.alpha(0.08) : nil)
            ink = selected ? Theme.accent.mix(Theme.text, 0.8) : (over ? Theme.text.color : Theme.muted.color)
        case .category:
            fill = selected ? Theme.accent.alpha(0.2) : (over ? Theme.text.alpha(0.07) : nil)
        case .chip:
            fill = Theme.panel2.color
            stroke = selected ? Theme.ok.color : (over ? Theme.accent.color : Theme.line.color)
        case .segment:
            fill = selected ? Theme.panel.color : nil
            ink = selected ? Theme.text.color : Theme.muted.color
        case .pill:
            let on = state == .on
            fill = on ? Theme.accent.alpha(0.15) : (over ? Theme.text.alpha(0.07) : nil)
            stroke = on ? Theme.accent.alpha(0.45) : Theme.line.color
            ink = on ? Theme.text.color : Theme.muted.color
        }
        if let symbolColor, isEnabled { ink = symbolColor }

        let alpha: CGFloat = isEnabled ? 1 : 0.45
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.saveGState()
        context.setAlpha(alpha)
        context.beginTransparencyLayer(auxiliaryInfo: nil)
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: cornerRadius, yRadius: cornerRadius)
        if kind == .segment && selected {
            let shadow = NSShadow()
            shadow.shadowColor = NSColor.black.withAlphaComponent(0.25)
            shadow.shadowBlurRadius = 3
            shadow.shadowOffset = NSSize(width: 0, height: -1)
            shadow.set()
        }
        if let fill { fill.setFill(); path.fill() }
        NSShadow().set()
        if let stroke { stroke.setStroke(); path.lineWidth = 1; path.stroke() }
        if isHighlighted { Theme.text.alpha(0.12).setFill(); path.fill() }

        let glyph = symbolName.flatMap { UI.symbol($0, symbolSize ?? (sizeClass == .small ? 12 : (kind == .nav ? 14 : 13)), ink) }
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        let text = NSAttributedString(string: iconOnly ? "" : title, attributes: [
            .font: labelFont, .foregroundColor: ink, .paragraphStyle: style])
        let textSize = text.size()
        let gap: CGFloat = kind == .nav ? 10 : 6
        let glyphSlot: CGFloat = glyph == nil ? 0 : (kind == .nav ? 17 : max(14, glyph!.size.width))
        let textWidth = iconOnly ? 0 : min(ceil(textSize.width), bounds.width - glyphSlot - (glyph == nil ? 8 : gap + 8))
        var x = kind == .nav || kind == .category ? 10 : floor((bounds.width - glyphSlot - (glyph != nil && !iconOnly ? gap : 0) - textWidth) / 2)
        if let glyph {
            let size = glyph.size
            let rect = NSRect(x: x + (glyphSlot - size.width) / 2, y: floor((bounds.height - size.height) / 2),
                              width: size.width, height: size.height)
            glyph.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            x += glyphSlot + gap
        }
        if !iconOnly {
            text.draw(with: NSRect(x: x, y: floor((bounds.height - textSize.height) / 2), width: textWidth + 1, height: ceil(textSize.height)),
                      options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        }
        context.endTransparencyLayer()
        context.restoreGState()
    }

    override var focusRingMaskBounds: NSRect { bounds }
    override func drawFocusRingMask() {
        NSBezierPath(roundedRect: bounds, xRadius: cornerRadius, yRadius: cornerRadius).fill()
    }
}

// Interruptor 36×21. O estado continua em `state`, como numa caixa de seleção.
final class Switch: NSButton {
    static let size = NSSize(width: 36, height: 21)

    init(_ label: String = "", target: AnyObject? = nil, action: Selector? = nil) {
        super.init(frame: NSRect(origin: .zero, size: Self.size))
        title = label
        isBordered = false
        setButtonType(.pushOnPushOff)
        self.target = target
        self.action = action
        setAccessibilityLabel(label)
        setAccessibilitySubrole(.switch)
    }
    required init?(coder: NSCoder) { nil }
    override var isFlipped: Bool { true }
    override var state: NSControl.StateValue { didSet { needsDisplay = true } }
    override var intrinsicContentSize: NSSize { Self.size }
    override func draw(_ dirtyRect: NSRect) {
        let on = state == .on
        let track = NSRect(x: 0, y: (bounds.height - 21) / 2, width: 36, height: 21)
        let alpha: CGFloat = isEnabled ? 1 : 0.45
        (on ? Theme.ok.alpha(alpha) : Theme.muted.alpha(0.45 * alpha)).setFill()
        NSBezierPath(roundedRect: track, xRadius: 10.5, yRadius: 10.5).fill()
        NSColor.white.withAlphaComponent(alpha).setFill()
        NSBezierPath(ovalIn: NSRect(x: on ? 17 : 2, y: track.minY + 2, width: 17, height: 17)).fill()
    }
    override var focusRingMaskBounds: NSRect { bounds }
    override func drawFocusRingMask() {
        NSBezierPath(roundedRect: bounds, xRadius: 10.5, yRadius: 10.5).fill()
    }
}

final class Segmented: NSView {
    private var buttons: [Btn] = []
    weak var target: AnyObject?
    var action: Selector?
    var onChange: ((Int) -> Void)?
    var fillEqually = false
    var selectedSegment = -1 { didSet { syncSelection() } }
    var isEnabled = true { didSet { buttons.forEach { $0.isEnabled = isEnabled } } }
    var segmentCount: Int { buttons.count }

    override var isFlipped: Bool { true }

    init(_ labels: [String], target: AnyObject? = nil, action: Selector? = nil) {
        super.init(frame: .zero)
        self.target = target
        self.action = action
        wantsLayer = true
        for (index, label) in labels.enumerated() {
            let button = Btn(label, .segment, .small, onClick: { [weak self] in self?.pick(index) })
            buttons.append(button)
            addSubview(button)
        }
    }
    required init?(coder: NSCoder) { nil }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        guard let layer else { return }
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer.backgroundColor = Theme.text.alpha(0.07).cgColor
            layer.cornerRadius = 9
        }
    }

    private func pick(_ index: Int) {
        selectedSegment = index
        onChange?(index)
        if let action { NSApp.sendAction(action, to: target, from: self) }
    }

    func setLabel(_ label: String, forSegment index: Int) {
        guard buttons.indices.contains(index) else { return }
        buttons[index].title = label
        arrange()
    }

    func label(forSegment index: Int) -> String? {
        buttons.indices.contains(index) ? buttons[index].title : nil
    }

    var idealWidth: CGFloat {
        let widths = buttons.map { UI.width($0.title, UI.font(12, .medium)) + 20 }
        let total = fillEqually ? (widths.max() ?? 0) * CGFloat(widths.count) : widths.reduce(0, +)
        return total + 4
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        arrange()
    }

    private func arrange() {
        guard !buttons.isEmpty, bounds.width > 4 else { return }
        let inner = bounds.width - 4
        let natural = buttons.map { UI.width($0.title, UI.font(12, .medium)) + 20 }
        let total = natural.reduce(0, +)
        var x: CGFloat = 2
        for (index, button) in buttons.enumerated() {
            let width = fillEqually ? inner / CGFloat(buttons.count)
                : natural[index] + (inner - total) / CGFloat(buttons.count)
            button.frame = NSRect(x: x, y: 2, width: width, height: bounds.height - 4)
            x += width
        }
    }

    private func syncSelection() {
        for (index, button) in buttons.enumerated() { button.selected = index == selectedSegment }
    }
}

// Popup nativo com a moldura de campo do protótipo.
final class Popup: NSPopUpButton {
    init() {
        super.init(frame: .zero, pullsDown: false)
        isBordered = false
        font = UI.font(13)
    }
    required init?(coder: NSCoder) { nil }
    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Theme.radiusSmall, yRadius: Theme.radiusSmall)
        Theme.field.color.setFill()
        path.fill()
        Theme.line.color.setStroke()
        path.stroke()
        super.draw(dirtyRect)
    }
}

private func centeredTextRect(_ cell: NSCell, _ rect: NSRect, inset: CGFloat) -> NSRect {
    let height = min(rect.height, UI.lineHeight(cell.font ?? UI.font(13)) + 1)
    return NSRect(x: rect.minX + inset, y: rect.minY + floor((rect.height - height) / 2),
                  width: rect.width - inset * 2, height: height)
}

final class PaddedCell: NSTextFieldCell {
    var inset: CGFloat = 8
    override func drawingRect(forBounds rect: NSRect) -> NSRect { centeredTextRect(self, rect, inset: inset) }
    override func select(withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?, start selStart: Int, length selLength: Int) {
        super.select(withFrame: drawingRect(forBounds: rect), in: controlView, editor: textObj, delegate: delegate, start: selStart, length: selLength)
    }
    override func edit(withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?, event: NSEvent?) {
        super.edit(withFrame: drawingRect(forBounds: rect), in: controlView, editor: textObj, delegate: delegate, event: event)
    }
}

final class PaddedSecureCell: NSSecureTextFieldCell {
    override func drawingRect(forBounds rect: NSRect) -> NSRect { centeredTextRect(self, rect, inset: 8) }
    override func select(withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?, start selStart: Int, length selLength: Int) {
        super.select(withFrame: drawingRect(forBounds: rect), in: controlView, editor: textObj, delegate: delegate, start: selStart, length: selLength)
    }
    override func edit(withFrame rect: NSRect, in controlView: NSView, editor textObj: NSText, delegate: Any?, event: NSEvent?) {
        super.edit(withFrame: drawingRect(forBounds: rect), in: controlView, editor: textObj, delegate: delegate, event: event)
    }
}

private func drawFieldFrame(_ bounds: NSRect) {
    let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Theme.radiusSmall, yRadius: Theme.radiusSmall)
    Theme.field.color.setFill()
    path.fill()
    Theme.line.color.setStroke()
    path.stroke()
}

final class InputField: NSTextField {
    override class var cellClass: AnyClass? { get { PaddedCell.self } set {} }
    override init(frame: NSRect) {
        super.init(frame: frame)
        isEditable = true
        isSelectable = true
        isBordered = false
        drawsBackground = false
        cell?.isScrollable = true
        cell?.usesSingleLineMode = true
        textColor = Theme.text.color
        font = UI.font(13)
    }
    required init?(coder: NSCoder) { nil }
    override func draw(_ dirtyRect: NSRect) {
        drawFieldFrame(bounds)
        super.draw(dirtyRect)
    }
}

final class SecureInput: NSSecureTextField {
    override class var cellClass: AnyClass? { get { PaddedSecureCell.self } set {} }
    override init(frame: NSRect) {
        super.init(frame: frame)
        isEditable = true
        isSelectable = true
        isBordered = false
        drawsBackground = false
        cell?.isScrollable = true
        cell?.usesSingleLineMode = true
        textColor = Theme.text.color
        font = UI.font(13)
    }
    required init?(coder: NSCoder) { nil }
    override func draw(_ dirtyRect: NSRect) {
        drawFieldFrame(bounds)
        super.draw(dirtyRect)
    }
}

// Selo (badge) e etiqueta (tag). São rótulos de texto para continuarem acessíveis.
final class Chip: NSTextField {
    enum Style { case badge(Tone), tag, code }
    private var style: Style = .tag

    override class var cellClass: AnyClass? { get { PaddedCell.self } set {} }

    convenience init(_ text: String, _ style: Style) {
        self.init(frame: .zero)
        self.style = style
        isEditable = false
        isSelectable = false
        isBordered = false
        drawsBackground = false
        (cell as? PaddedCell)?.inset = 0
        alignment = .center
        lineBreakMode = .byTruncatingTail
        stringValue = text
        switch style {
        case .badge(let tone):
            font = UI.font(11.5, .semibold)
            textColor = tone.token.mix(Theme.text, 0.75)
        case .tag:
            font = UI.font(10.5, .semibold)
            textColor = Theme.muted.color
        case .code:
            font = UI.mono(10.5)
            textColor = Theme.muted.color
        }
        frame.size = intrinsicContentSize
    }

    override var intrinsicContentSize: NSSize {
        let width = UI.width(stringValue, font ?? UI.font(11))
        switch style {
        case .badge: return NSSize(width: width + 20, height: 20)
        case .tag: return NSSize(width: width + 16, height: 17)
        case .code: return NSSize(width: width + 14, height: 17)
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        let rect = bounds.insetBy(dx: 0.5, dy: 0.5)
        switch style {
        case .badge(let tone):
            tone.token.alpha(0.15).setFill()
            NSBezierPath(roundedRect: rect, xRadius: rect.height / 2, yRadius: rect.height / 2).fill()
        case .tag:
            Theme.line.color.setStroke()
            NSBezierPath(roundedRect: rect, xRadius: 5, yRadius: 5).stroke()
        case .code:
            Theme.panel.color.setFill()
            let path = NSBezierPath(roundedRect: rect, xRadius: 5, yRadius: 5)
            path.fill()
            Theme.line.color.setStroke()
            path.stroke()
        }
        super.draw(dirtyRect)
    }
}

// Caixa de texto somente leitura, com rolagem, para o trace dos detalhes.
func makeTraceBox(_ text: String, frame: NSRect) -> Surface {
    let box = Surface(frame: frame, fill: Theme.field.color, border: Theme.line.color, radius: Theme.radiusSmall)
    let scroll = NSScrollView(frame: box.bounds.insetBy(dx: 3, dy: 3))
    scroll.drawsBackground = false
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    let view = NSTextView(frame: NSRect(origin: .zero, size: scroll.contentSize))
    view.isEditable = false
    view.isSelectable = true
    view.drawsBackground = false
    view.font = UI.mono(11)
    view.textColor = Theme.muted.color
    view.textContainerInset = NSSize(width: 2, height: 3)
    view.autoresizingMask = [.width]
    view.string = text
    scroll.documentView = view
    box.addSubview(scroll)
    return box
}

// Card de alerta (erro, aviso e permissão): superfície neutra, borda de 1 px e uma
// linha de ações, com o trace recolhido em "Detalhes".
struct AlertCardSpec {
    var tone: Tone
    var title: String
    var code: String? = nil
    var body: String? = nil
    var step: String? = nil
    var actions: [NSButton] = []
    var detail: String? = nil
    var detailNote: String? = nil
    var detailButtons: [NSButton] = []
    var expanded = false
    var onToggle: (() -> Void)? = nil
    var onClose: (() -> Void)? = nil
    var closeButton: NSButton? = nil
}

enum AlertCard {
    // Posiciona o card em `parent`, em coordenadas invertidas (y para baixo), e
    // devolve a altura usada. Botões ainda sem pai viram filhos de `parent`; os que já
    // têm pai (persistentes, no mesmo sistema de coordenadas) só são reposicionados.
    // `extra` recebe (y, x, largura) e devolve a altura usada entre o corpo e o passo.
    @discardableResult
    static func add(_ spec: AlertCardSpec, to parent: NSView, x: CGFloat, y: CGFloat, width: CGFloat,
                    extra: ((CGFloat, CGFloat, CGFloat) -> CGFloat)? = nil) -> CGFloat {
        let card = Surface(frame: .zero, fill: Theme.panel2.color, border: Theme.line.color, radius: Theme.radius)
        parent.addSubview(card)
        let innerX = x + 12
        let innerW = width - 24
        var cy = y + 10

        let mark = Surface(frame: NSRect(x: innerX, y: cy, width: 22, height: 22), fill: spec.tone.token.alpha(0.14), radius: 6)
        parent.addSubview(mark)
        parent.addSubview(UI.icon(spec.tone == .ok ? "checkmark.shield" : "exclamationmark.triangle", 12, spec.tone.token.color,
                                  frame: NSRect(x: innerX + 3, y: cy + 3, width: 16, height: 16), .semibold))
        let closeW: CGFloat = spec.onClose != nil || spec.closeButton != nil ? 30 : 0
        let chip = spec.code.map { Chip($0, .code) }
        let chipW = chip.map { $0.frame.width + 8 } ?? 0
        let titleFont = UI.font(13, .semibold)
        let available = innerW - 30 - closeW - chipW
        let titleW = min(available, UI.width(spec.title, titleFont) + 6)
        let titleH = UI.height(spec.title, titleFont, width: max(titleW, 40))
        let title = UI.wrapping(spec.title, 13, .semibold)
        title.frame = NSRect(x: innerX + 30, y: cy + max(0, (22 - titleH) / 2), width: titleW, height: titleH)
        parent.addSubview(title)
        if let chip {
            chip.setFrameOrigin(NSPoint(x: innerX + 30 + titleW + 6, y: cy + 3))
            parent.addSubview(chip)
        }
        if spec.onClose != nil || spec.closeButton != nil {
            let close = spec.closeButton ?? Btn.icon("xmark", "Fechar", size: 11, onClick: spec.onClose)
            close.frame = NSRect(x: innerX + innerW - 22, y: cy, width: 22, height: 22)
            parent.addSubview(close)
        }
        cy += max(22, titleH) + 6

        if let body = spec.body, !body.isEmpty {
            let h = UI.height(body, UI.font(13), width: innerW)
            let label = UI.wrapping(body)
            label.frame = NSRect(x: innerX, y: cy, width: innerW, height: h)
            parent.addSubview(label)
            cy += h + 6
        }
        if let extra {
            let used = extra(cy, innerX, innerW)
            if used > 0 { cy += used + 6 }
        }
        if let step = spec.step, !step.isEmpty {
            let h = UI.height(step, UI.font(12), width: innerW)
            let label = UI.wrapping(step, 12, .regular, Theme.muted.color)
            label.frame = NSRect(x: innerX, y: cy, width: innerW, height: h)
            parent.addSubview(label)
            cy += h + 6
        }

        if !spec.actions.isEmpty || spec.detail != nil {
            cy += 2
            var bx = innerX
            for button in spec.actions {
                let size = button.intrinsicContentSize
                button.frame = NSRect(x: bx, y: cy, width: size.width, height: size.height)
                button.isHidden = false
                if button.superview == nil { parent.addSubview(button) }
                bx += size.width + 6
            }
            if spec.detail != nil, let toggle = spec.onToggle {
                let more = Btn(spec.expanded ? "Detalhes ▴" : "Detalhes ▾", .link, .small, onClick: toggle)
                more.reserve = ["Detalhes ▾", "Detalhes ▴"]
                let w = more.intrinsicContentSize.width
                more.frame = NSRect(x: innerX + innerW - w, y: cy, width: w, height: 26)
                parent.addSubview(more)
            }
            cy += 26 + 6
        }

        if spec.expanded, let detail = spec.detail {
            parent.addSubview(UI.line(NSRect(x: innerX, y: cy, width: innerW, height: 1)))
            cy += 9
            let traceH = min(110, max(34, UI.height(detail, UI.mono(11), width: innerW - 20) + 12))
            parent.addSubview(makeTraceBox(detail, frame: NSRect(x: innerX, y: cy, width: innerW, height: traceH)))
            cy += traceH + 7
            if let note = spec.detailNote {
                let h = UI.height(note, UI.font(12), width: innerW)
                let label = UI.wrapping(note, 12, .regular, Theme.muted.color)
                label.frame = NSRect(x: innerX, y: cy, width: innerW, height: h)
                parent.addSubview(label)
                cy += h + 7
            }
            var bx = innerX
            for button in spec.detailButtons {
                let size = button.intrinsicContentSize
                if bx + size.width > innerX + innerW { bx = innerX; cy += 30 }
                button.frame = NSRect(x: bx, y: cy, width: size.width, height: size.height)
                button.isHidden = false
                if button.superview == nil { parent.addSubview(button) }
                bx += size.width + 6
            }
            if !spec.detailButtons.isEmpty { cy += 26 + 6 }
        }

        cy += 4
        card.frame = NSRect(x: x, y: y, width: width, height: cy - y)
        card.setAccessibilityElement(true)
        card.setAccessibilityRole(.group)
        card.setAccessibilityLabel(spec.title)
        return cy - y
    }
}

// Aviso curto no rodapé da janela.
enum Toast {
    static func show(_ message: String, in window: NSWindow) {
        guard let root = window.contentView else { return }
        root.subviews.filter { $0.identifier?.rawValue == "toast" }.forEach { $0.removeFromSuperview() }
        let font = UI.font(12.5, .medium)
        let width = min(root.bounds.width * 0.8, UI.width(message, font) + 36)
        let y = root.isFlipped ? root.bounds.height - 18 - 34 : 18
        let box = Surface(frame: NSRect(x: floor((root.bounds.width - width) / 2), y: y, width: width, height: 34),
                          fill: NSColor(white: 0.07, alpha: 0.94), border: NSColor(white: 1, alpha: 0.12), radius: 10)
        box.identifier = NSUserInterfaceItemIdentifier("toast")
        let label = UI.label(message, 12.5, .medium, .white)
        label.alignment = .center
        label.frame = NSRect(x: 10, y: 8, width: width - 20, height: 18)
        box.addSubview(label)
        root.addSubview(box)
        NSAccessibility.post(element: window, notification: .announcementRequested,
                             userInfo: [.announcement: message, .priority: NSAccessibilityPriorityLevel.medium.rawValue])
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.6) { [weak box] in box?.removeFromSuperview() }
    }
}

// Pílula única de status do Host, na barra superior. Largura fixa (200 pt).
final class StatusPill: Btn {
    static let size = NSSize(width: 200, height: 24)

    override var intrinsicContentSize: NSSize { Self.size }

    override func draw(_ dirtyRect: NSRect) {
        let tone = self.tone ?? .mute
        let rect = bounds.insetBy(dx: 0.5, dy: 0.5)
        let path = NSBezierPath(roundedRect: rect, xRadius: rect.height / 2, yRadius: rect.height / 2)
        tone.token.alpha(isHighlighted ? 0.24 : 0.14).setFill()
        path.fill()
        Theme.line.color.setStroke()
        path.stroke()
        let ink = tone.token.mix(Theme.text, 0.7)
        let text = NSMutableAttributedString(string: title, attributes: [.font: UI.font(11.5, .semibold), .foregroundColor: ink])
        text.append(NSAttributedString(string: "  ▾", attributes: [.font: UI.font(9), .foregroundColor: ink]))
        let size = text.size()
        text.draw(at: NSPoint(x: floor((bounds.width - size.width) / 2), y: floor((bounds.height - size.height) / 2)))
    }
}

// Ícone de permissão na linha do aparelho: ligado em destaque, desligado riscado.
final class PermIcon: Btn {
    override var intrinsicContentSize: NSSize { NSSize(width: 24, height: 24) }

    override func draw(_ dirtyRect: NSRect) {
        let on = selected
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 6, yRadius: 6)
        if on { Theme.accent.alpha(0.15).setFill(); path.fill() }
        if isHighlighted { Theme.text.alpha(0.12).setFill(); path.fill() }
        let ink = on ? Theme.accent.color : Theme.muted.alpha(isEnabled ? 0.6 : 0.35)
        if let glyph = symbolName.flatMap({ UI.symbol($0, 11, ink) }) {
            let size = glyph.size
            glyph.draw(in: NSRect(x: (bounds.width - size.width) / 2, y: (bounds.height - size.height) / 2,
                                  width: size.width, height: size.height),
                       from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        }
        if !on {
            let slash = NSBezierPath()
            slash.move(to: NSPoint(x: 5, y: bounds.height - 5))
            slash.line(to: NSPoint(x: bounds.width - 5, y: 5))
            slash.lineWidth = 1.4
            ink.setStroke()
            slash.stroke()
        }
    }
}

// Chip de endereço: rótulo, valor em mono e cópia com confirmação no mesmo espaço.
final class IPChip: Btn {
    private var tagText = ""
    private var value = ""
    var copied = false { didSet { needsDisplay = true } }

    convenience init(tag: String, value: String, onClick: @escaping () -> Void) {
        self.init("Copiar \(value)", .chip, .regular, onClick: onClick)
        tagText = tag.uppercased()
        self.value = value
        toolTip = "Copiar \(value)"
        setAccessibilityLabel("Copiar \(tag) \(value)")
    }

    private var tagFont: NSFont { UI.font(10.5, .bold) }
    private var valueFont: NSFont { UI.mono(12) }
    private var swapWidth: CGFloat { UI.width("Copiado!", UI.font(11, .bold)) }

    override var intrinsicContentSize: NSSize {
        NSSize(width: UI.width(tagText, tagFont) + UI.width(value, valueFont) + swapWidth + 36, height: 29)
    }

    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Theme.radiusSmall, yRadius: Theme.radiusSmall)
        Theme.panel2.color.setFill()
        path.fill()
        (copied ? Theme.ok.color : Theme.line.color).setStroke()
        path.stroke()
        var x: CGFloat = 10
        func put(_ text: String, _ font: NSFont, _ color: NSColor) {
            let string = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color])
            let size = string.size()
            string.draw(at: NSPoint(x: x, y: floor((bounds.height - size.height) / 2)))
            x += ceil(size.width) + 8
        }
        put(tagText, tagFont, Theme.muted.color)
        put(value, valueFont, Theme.text.color)
        if copied {
            put("Copiado!", UI.font(11, .bold), Theme.ok.mix(Theme.text, 0.75))
        } else if let glyph = UI.symbol("doc.on.doc", 11, Theme.muted.color) {
            glyph.draw(in: NSRect(x: bounds.width - 10 - glyph.size.width, y: (bounds.height - glyph.size.height) / 2,
                                  width: glyph.size.width, height: glyph.size.height),
                       from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        }
    }
}

// Linha de ajuste: título e dica à esquerda, controle à direita (ou embaixo, se não couber).
struct SettingRow {
    var title: String
    var hint: String? = nil
    var controlSize: NSSize
    var views: [NSView]
    // Posiciona `views` dentro da área do controle; sem isto, a primeira ocupa a área toda.
    var arrange: ((NSRect) -> Void)? = nil

    // Dica que muda com o valor: o rótulo é persistente e reserva `hintLines` linhas.
    var hintView: NSTextField? = nil
    var hintLines = 1

    init(_ title: String, _ hint: String? = nil, control: NSView, size: NSSize) {
        self.title = title
        self.hint = hint
        self.controlSize = size
        self.views = [control]
    }

    init(_ title: String, _ hint: String? = nil, size: NSSize, views: [NSView], arrange: @escaping (NSRect) -> Void) {
        self.title = title
        self.hint = hint
        self.controlSize = size
        self.views = views
        self.arrange = arrange
    }
}

enum SettingsGroup {
    @discardableResult
    static func add(_ rows: [SettingRow], to parent: NSView, x: CGFloat, y: CGFloat, width: CGFloat) -> CGFloat {
        let card = UI.card(.zero)
        parent.addSubview(card)
        let innerX = x + 13
        let innerW = width - 26
        var cy = y + 4
        for (index, row) in rows.enumerated() {
            if index > 0 { parent.addSubview(UI.line(NSRect(x: x + 1, y: cy, width: width - 2, height: 1))); cy += 1 }
            let beside = row.controlSize.width + 190 <= innerW || row.controlSize.width <= 60
            let textW = beside ? innerW - row.controlSize.width - 14 : innerW
            let titleH = UI.height(row.title, UI.font(13, .medium), width: textW)
            let lineH = UI.lineHeight(UI.font(11.5))
            let hintH = row.hintView.map { view in
                max(lineH * CGFloat(row.hintLines), UI.height(view.stringValue, UI.font(11.5), width: textW)) + 1
            } ?? row.hint.map { UI.height($0, UI.font(11.5), width: textW) } ?? 0
            let textH = titleH + hintH
            let rowH = beside ? max(textH, row.controlSize.height) + 18 : textH + row.controlSize.height + 24
            let textY = beside ? cy + floor((rowH - textH) / 2) : cy + 9
            let title = UI.wrapping(row.title, 13, .medium)
            title.frame = NSRect(x: innerX, y: textY, width: textW, height: titleH)
            parent.addSubview(title)
            if let view = row.hintView {
                view.font = UI.font(11.5)
                view.textColor = Theme.muted.color
                view.maximumNumberOfLines = 0
                view.lineBreakMode = .byWordWrapping
                view.frame = NSRect(x: innerX, y: textY + titleH, width: textW, height: hintH)
                view.isHidden = false
                parent.addSubview(view)
            } else if let hint = row.hint {
                let label = UI.wrapping(hint, 11.5, .regular, Theme.muted.color)
                label.frame = NSRect(x: innerX, y: textY + titleH, width: textW, height: hintH)
                parent.addSubview(label)
            }
            let controlW = min(row.controlSize.width, innerW)
            let area = beside
                ? NSRect(x: innerX + innerW - controlW, y: cy + floor((rowH - row.controlSize.height) / 2), width: controlW, height: row.controlSize.height)
                : NSRect(x: innerX, y: textY + textH + 7, width: controlW, height: row.controlSize.height)
            for view in row.views {
                parent.addSubview(view)
                view.setAccessibilityLabel(view.accessibilityLabel()?.isEmpty == false ? view.accessibilityLabel() : row.title)
            }
            if let arrange = row.arrange { arrange(area) } else { row.views.first?.frame = area }
            cy += rowH
        }
        cy += 4
        card.frame = NSRect(x: x, y: y, width: width, height: cy - y)
        return cy - y
    }
}

// Linha principal de um aparelho pareado: ícone, nome e estado; clique expande.
final class DeviceButton: Btn {
    private var detail = ""

    convenience init(name: String, detail: String, symbol: String, onClick: @escaping () -> Void) {
        self.init(name, .icon, .regular, symbol: symbol, onClick: onClick)
        self.detail = detail
        setAccessibilityLabel("\(name), \(detail)")
    }

    override func draw(_ dirtyRect: NSRect) {
        if isHighlighted {
            Theme.text.alpha(0.1).setFill()
            NSBezierPath(roundedRect: bounds, xRadius: Theme.radiusSmall, yRadius: Theme.radiusSmall).fill()
        }
        if let glyph = symbolName.flatMap({ UI.symbol($0, 13, Theme.text.color) }) {
            let width = min(22, glyph.size.width)
            glyph.draw(in: NSRect(x: 6, y: (bounds.height - glyph.size.height * width / glyph.size.width) / 2,
                                  width: width, height: glyph.size.height * width / glyph.size.width),
                       from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        }
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        let x: CGFloat = 36
        (title as NSString).draw(in: NSRect(x: x, y: 2, width: bounds.width - x - 4, height: 17), withAttributes: [
            .font: UI.font(13, .semibold), .foregroundColor: Theme.text.color, .paragraphStyle: style])
        (detail as NSString).draw(in: NSRect(x: x, y: 19, width: bounds.width - x - 4, height: 15), withAttributes: [
            .font: UI.font(11), .foregroundColor: Theme.muted.color, .paragraphStyle: style])
    }
}

// Linha de um perfil: ícone, nome e o que ele faz. O escolhido fica com o fundo e a borda de destaque.
final class ProfileButton: Btn {
    private var detail = ""
    var trailing: CGFloat = 8

    convenience init(name: String, detail: String, symbol: String, onClick: @escaping () -> Void) {
        self.init(name, .icon, .regular, symbol: symbol, onClick: onClick)
        self.detail = detail
        toolTip = "\(name): \(detail)"
        setAccessibilityLabel("Perfil \(name), \(detail)")
    }

    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Theme.radiusSmall, yRadius: Theme.radiusSmall)
        if selected {
            Theme.accent.alpha(0.16).setFill()
            path.fill()
            Theme.accent.alpha(0.55).setStroke()
            path.stroke()
        }
        if isHighlighted || (hovered && !selected) {
            Theme.text.alpha(isHighlighted ? 0.1 : 0.05).setFill()
            path.fill()
        }
        let ink = selected ? Theme.accent.mix(Theme.text, 0.8) : Theme.muted.color
        if let glyph = symbolName.flatMap({ UI.symbol($0, 14, ink) }) {
            glyph.draw(in: NSRect(x: 8 + (22 - glyph.size.width) / 2, y: (bounds.height - glyph.size.height) / 2,
                                  width: glyph.size.width, height: glyph.size.height),
                       from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        }
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        let x: CGFloat = 38, width = bounds.width - x - trailing
        (title as NSString).draw(in: NSRect(x: x, y: 5, width: width, height: 17), withAttributes: [
            .font: UI.font(13, .semibold), .foregroundColor: Theme.text.color, .paragraphStyle: style])
        (detail as NSString).draw(in: NSRect(x: x, y: 22, width: width, height: 15), withAttributes: [
            .font: UI.font(11), .foregroundColor: Theme.muted.color, .paragraphStyle: style])
    }
}
