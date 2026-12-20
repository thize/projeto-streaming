import Cocoa

// Only for the CLI child launched by a sharing panel. Keep the original
// Process alive through shutdown, even if a new session replaces it.
enum SharingService {
    static func stop(_ child: Process?, commands: FileHandle?) {
        defer { try? commands?.close() }
        guard let child, child.isRunning else { return }
        // Arm before writing: a stalled child can also leave a full input pipe.
        DispatchQueue.global(qos:.userInitiated).asyncAfter(deadline:.now()+1) {
            if child.isRunning { child.terminate() }
        }
        try? commands?.write(contentsOf:Data("quit\n".utf8))
    }
}

/// A sheet owns one host child. It never receives invitations or pairing secrets.
final class RoomPanel: NSObject {
    struct Device {
        let id: String
        let label: String
        let control: Bool
    }
    private struct Row {
        let name = NSTextField(labelWithString:"")
        let device = NSPopUpButton()
        let app = NSPopUpButton()
        let status = NSTextField(labelWithString: "")
        let grant = NSButton(title: "Dar controle", target: nil, action: nil)
        let remove = NSButton(title: "Retirar", target: nil, action: nil)
    }
    private let window = NSPanel(contentRect: NSMakeRect(0,0,610,476),styleMask: [.titled],backing: .buffered,defer: false)
    private let mode = NSPopUpButton()
    private let source = NSPopUpButton()
    private let quality = NSPopUpButton()
    private let activeTitle = NSTextField(labelWithString:"")
    private let details = NSTextField(wrappingLabelWithString: "")
    private let message = NSTextField(wrappingLabelWithString: "")
    private let action = NSButton(title: "Abrir sala",target:nil,action:nil)
    private let close = NSButton(title:"Fechar",target:nil,action:nil)
    private let control = NSButton(checkboxWithTitle:"Permitir controle do app em primeiro plano",target:nil,action:nil)
    private let audio = NSButton(checkboxWithTitle:"Compartilhar áudio do sistema",target:nil,action:nil)
    private let slots = (0..<4).map { _ in Row() }
    private let devices: [Device]
    private let address: String
    private let display: String
    private let executable: URL
    private let environment: [String:String]
    private let canCapture: () -> Bool
    private let canControl: () -> Bool
    private var process: Process?
    private var commands: FileHandle?
    private var selectedApps: [NSRunningApplication] = []
    private var watch: Timer?
    private var joined = Set<String>()
    private var removed = Set<String>()
    private var revoking = Set<String>()
    private var revoked = Set<String>()
    private var ready = Set<String>()
    private var owner = ""
    private var active: Bool { process != nil }
    private var independent: Bool { mode.indexOfSelectedItem >= 2 }
    private var synthetic: Bool { mode.indexOfSelectedItem % 2 == 0 }
    private var fullScreen: Bool { !synthetic && !independent && source.indexOfSelectedItem == 0 }
    private var participants: [Device] { slots.compactMap { device($0) } }
    private func device(_ row: Row) -> Device? {
        let index = row.device.indexOfSelectedItem - 1
        return devices.indices.contains(index) ? devices[index] : nil
    }
    private func app(_ popup: NSPopUpButton) -> NSRunningApplication? {
        popup.selectedItem?.representedObject as? NSRunningApplication
    }

    init(devices: [Device], address: String, display: String, name: String,
         apps: [NSRunningApplication], executable: URL, environment: [String:String],
         canCapture: @escaping () -> Bool = { CGPreflightScreenCaptureAccess() },
         canControl: @escaping () -> Bool = { AXIsProcessTrusted() }) {
        self.canCapture = canCapture
        self.canControl = canControl
        self.devices = devices
        self.address = address
        self.display = display
        self.environment = environment
        self.executable = executable
        super.init()
        window.isReleasedWhenClosed = false
        window.title = "Sala local"
        func place(_ view: NSView, _ x: Int, _ top: Int, _ w: Int, _ h: Int) {
            view.frame = NSRect(x:x,y:476-top-h,width:w,height:h)
            window.contentView?.addSubview(view)
        }
        func menu(_ button: NSPopUpButton,_ label: String) {
            button.setAccessibilityLabel(label)
            button.target = self
            button.action = #selector(changed)
        }
        let title = NSTextField(labelWithString:"Sala local")
        title.font = .systemFont(ofSize:21, weight:.semibold)
        place(title,24,18,164,30)
        let location = NSTextField(labelWithString:name + "  ·  " + address)
        location.textColor = .secondaryLabelColor
        location.alignment = .right
        location.lineBreakMode = .byTruncatingMiddle
        location.isSelectable = true
        place(location,184,23,400,22)
        mode.addItems(withTitles:["Demonstração compartilhada","Tela ou app compartilhado","Demonstrações independentes","Apps independentes · experimental"])
        quality.addItems(withTitles:["720p · 30 fps · 4 Mbps","1080p · 60 fps · 8 Mbps","Nativo · 60 fps · 12 Mbps"])
        menu(mode,"Tipo de sala")
        menu(quality,"Qualidade por participante")
        place(mode,20,59,322,30)
        place(quality,346,59,244,30)
        func addApps(_ list: NSPopUpButton, _ first: String) {
            list.addItem(withTitle:first)
            for item in apps {
                list.addItem(withTitle:(item.localizedName ?? "App") + " (\(item.processIdentifier))")
                list.lastItem?.representedObject = item
            }
        }
        addApps(source,"Tela inteira")
        menu(source,"Imagem compartilhada")
        activeTitle.font = .systemFont(ofSize:14,weight:.medium)
        activeTitle.lineBreakMode = .byTruncatingMiddle
        place(activeTitle,24,64,562,26)
        place(source,20,98,245,30)
        control.target = self
        control.action = #selector(changed)
        place(control,270,98,320,30)
        place(audio,270,98,320,30)
        details.textColor = .secondaryLabelColor
        place(details,24,96,560,40)
        let heading = NSTextField(labelWithString:"Participantes")
        heading.font = .systemFont(ofSize:14,weight:.semibold)
        place(heading,24,150,552,24)
        for (i,row) in slots.enumerated() {
            let y = 180+i*40
            row.device.addItem(withTitle:"Selecionar aparelho")
            for d in devices { row.device.menu?.addItem(withTitle:d.label,action:nil,keyEquivalent:"") }
            menu(row.device,"Aparelho \(i+1)")
            menu(row.app,"Aplicativo do aparelho \(i+1)")
            addApps(row.app,"Selecionar app")
            row.name.font = .systemFont(ofSize:13,weight:.medium)
            row.name.lineBreakMode = .byTruncatingMiddle
            place(row.name,24,y+6,244,22)
            place(row.device,20,y,250,30)
            place(row.app,274,y,316,30)
            row.status.textColor = .secondaryLabelColor
            place(row.status,278,y+6,116,22)
            row.grant.tag = i
            row.remove.tag = i
            row.grant.target = self
            row.remove.target = self
            row.grant.action = #selector(grant(_:))
            row.remove.action = #selector(remove(_:))
            row.remove.toolTip = "Retirar desta sala sem apagar o registro"
            place(row.grant,390,y,112,30)
            place(row.remove,510,y,80,30)
        }
        place(message,24,348,560,60)
        place(close,20,416,100,34)
        place(action,396,416,194,34)
        close.keyEquivalent = "\u{1b}"
        close.target = self
        close.action = #selector(dismiss)
        action.target = self
        action.action = #selector(toggle)
        changed()
    }

    func present(on parent: NSWindow) { parent.beginSheet(window) }
    @objc func dismiss() {
        stop()
        window.sheetParent?.endSheet(window)
    }
    @objc private func changed() {
        guard !active else { return }
        let shared = !synthetic && !independent
        source.isHidden = !shared
        control.isHidden = !shared || fullScreen
        audio.isHidden = !fullScreen
        if control.isHidden { control.state = .off }
        if audio.isHidden { audio.state = .off }
        details.isHidden = shared
        details.stringValue = synthetic ? "Use imagens e tons de teste sem mostrar o conteúdo do Mac." :
            "Escolha um app diferente para cada aparelho. Apenas imagem, sem áudio nem controle."
        let selected = participants
        action.isEnabled = false
        message.textColor = .secondaryLabelColor
        render()
        guard devices.count >= 2 else {
            message.stringValue = "Registre pelo menos dois aparelhos em Compartilhar este Mac antes de abrir uma sala."
            return
        }
        guard Set(selected.map(\.id)).count == selected.count else {
            message.stringValue = "Cada aparelho pode ocupar apenas uma vaga."
            return
        }
        guard selected.count >= 2 else {
            message.stringValue = "Escolha de dois a quatro aparelhos registrados. Todos entram como observadores."
            return
        }
        if independent && !synthetic {
            let ids = slots.filter { device($0) != nil }.compactMap { app($0.app)?.processIdentifier }
            guard Set(ids).count == selected.count else {
                message.stringValue = "Selecione um aplicativo diferente para cada participante."
                return
            }
        }
        let rate = [4,8,12][quality.indexOfSelectedItem] * selected.count
        let scope = fullScreen ? "Todos verão a tela inteira, inclusive notificações." :
            (synthetic ? "A demonstração não captura a tela." : "Somente os aplicativos escolhidos serão exibidos.")
        message.stringValue = "\(scope)\n\(selected.count) aparelhos · até \(rate) Mbps de vídeo · entrada em até 2 minutos"
        action.isEnabled = true
    }
    private func render() {
        for item in [mode,source,quality] { item.isEnabled = !active }
        control.isEnabled = !active
        audio.isEnabled = !active
        action.title = active ? "Encerrar sala" : "Abrir sala"
        action.bezelColor = active ? .systemRed : .controlAccentColor
        close.isHidden = active
        mode.isHidden = active
        quality.isHidden = active
        activeTitle.isHidden = !active
        activeTitle.stringValue = mode.title + "   ·   " + quality.title
        for row in slots {
            let id = device(row)?.id ?? ""
            let here = joined.contains(id)
            let showApp = independent && !synthetic && !active
            row.device.isEnabled = !active
            row.device.isHidden = active
            row.name.isHidden = !active || id.isEmpty
            row.name.stringValue = device(row)?.label ?? ""
            row.name.textColor = removed.contains(id) ? .secondaryLabelColor : .labelColor
            row.app.isHidden = !showApp
            row.app.isEnabled = !id.isEmpty
            row.status.isHidden = showApp
            row.status.textColor = here ? (id == owner ? .systemBlue : .labelColor) : .secondaryLabelColor
            if !active || id.isEmpty { row.status.stringValue = "" }
            else if revoking.contains(id) { row.status.stringValue = "Retirando…" }
            else if removed.contains(id) { row.status.stringValue = "Saiu" }
            else if !here { row.status.stringValue = "Aguardando" }
            else { row.status.stringValue = owner == id ? "Controlando" : "Observando" }
            row.grant.isHidden = !canGrant(row)
            row.grant.title = owner == id ? "Retomar" : "Dar controle"
            row.remove.isHidden = !active || id.isEmpty || removed.contains(id) || revoking.contains(id)
            row.grant.setAccessibilityLabel(row.grant.title + " · " + (device(row)?.label ?? ""))
            row.remove.setAccessibilityLabel("Retirar " + (device(row)?.label ?? ""))
        }
    }
    private func command(_ line: String) {
        try? commands?.write(contentsOf: Data((line+"\n").utf8))
    }
    private func permissionFailure() -> String? {
        guard !synthetic else { return nil }
        guard canCapture() else {
            return "Reative Gravação de Tela em Privacidade e Segurança do macOS."
        }
        if !independent && !fullScreen && control.state == .on && !canControl() {
            return "Reative Acessibilidade em Privacidade e Segurança ou abra a sala sem controle."
        }
        return nil
    }
    private func checkRoom() -> Bool {
        guard active else { return false }
        if let reason = permissionFailure() {
            stop()
            fail("Sala interrompida. " + reason)
            return false
        }
        if selectedApps.contains(where: { $0.isTerminated }) {
            stop()
            fail("O aplicativo compartilhado foi encerrado.")
            return false
        }
        return true
    }
    private func canGrant(_ row: Row) -> Bool {
        guard active, !independent, synthetic || (!fullScreen && control.state == .on),
              let d = device(row), d.control, joined.contains(d.id) else { return false }
        return !removed.contains(d.id) && !revoking.contains(d.id) && !revoked.contains(d.id)
    }
    @objc private func grant(_ sender: NSButton) {
        guard checkRoom(), slots.indices.contains(sender.tag), slots[sender.tag].grant === sender,
              canGrant(slots[sender.tag]), let d = device(slots[sender.tag]) else { return }
        command(owner == d.id ? "release" : "grant " + d.id)
    }
    @objc private func remove(_ sender: NSButton) {
        guard let child = process, slots.indices.contains(sender.tag), slots[sender.tag].remove === sender,
              let d = device(slots[sender.tag]), !removed.contains(d.id), !revoked.contains(d.id),
              revoking.insert(d.id).inserted else { return }
        render()
        do {
            guard let commands else { throw CocoaError(.fileWriteUnknown) }
            try commands.write(contentsOf:Data(("revoke " + d.id + "\n").utf8))
            DispatchQueue.main.asyncAfter(deadline:.now()+5) { [weak self, weak child] in
                guard let self, let child else { return }
                self.removalDeadline(d.id,child:child)
            }
        } catch {
            stop()
            fail("Sala interrompida. Não foi possível enviar a retirada do aparelho.")
        }
    }
    private func removalDeadline(_ id: String, child: Process) {
        guard process === child, revoking.contains(id) else { return }
        stop()
        fail("Sala interrompida. O serviço não confirmou a retirada do aparelho.")
    }
    func stop() {
        watch?.invalidate()
        watch = nil
        selectedApps.removeAll()
        SharingService.stop(process,commands:commands)
        commands = nil
        process = nil
        joined.removeAll()
        removed.removeAll()
        revoking.removeAll()
        revoked.removeAll()
        ready.removeAll()
        owner = ""
        audio.state = .off
        control.state = .off
        changed()
    }
    private func fail(_ reason: String) {
        message.stringValue = reason
        message.textColor = .systemRed
    }
    @objc private func toggle() {
        if active { stop(); return }
        changed()
        guard action.isEnabled else { return }
        selectedApps.removeAll()
        guard let host = StreamAddress(address) else { fail("Endereço inválido."); return }
        var args = [independent ? "isolated" : "room", synthetic ? "demo" : (independent ? "apps" : "desktop"),host.endpoint]
        var e = environment
        let profile = [(30,4000,720),(60,8000,1080),(60,12000,0)][quality.indexOfSelectedItem]
        e["STREAM_ROOM_LAN"] = "1"
        e["STREAM_UI_VIEW"] = "1"
        e["STREAM_MAC_DISPLAY"] = display
        e["STREAM_FPS"] = String(profile.0)
        e["STREAM_KBPS"] = String(profile.1)
        e["STREAM_ROOM_KBPS"] = String((profile.1+224)*participants.count*100/88+1)
        if profile.2 > 0 { e["STREAM_MAX_HEIGHT"] = String(profile.2) }
        if let reason = permissionFailure() { fail(reason); return }
        if !synthetic && !independent {
            if fullScreen {
                if audio.state == .on { e["STREAM_LOOPBACK"] = "1" }
            } else {
                guard let item = app(source), !item.isTerminated else { fail("Reabra a sala para escolher um app em execução."); return }
                selectedApps = [item]
                e["STREAM_MAC_APP"] = String(item.processIdentifier)
                if control.state == .on {
                    e["STREAM_INPUT"] = "1"
                    e["STREAM_GAME_PID"] = String(item.processIdentifier)
                }
            }
        }
        for row in slots {
            guard let d = device(row) else { continue }
            if independent && !synthetic {
                guard let item = app(row.app), !item.isTerminated else { fail("Um aplicativo foi encerrado. Reabra a sala."); return }
                selectedApps.append(item)
                args.append(d.id + "=" + String(item.processIdentifier))
            } else { args.append(d.id) }
        }
        let child = Process(), input = Pipe(), output = Pipe()
        child.environment = e
        child.arguments = args
        child.executableURL = executable
        child.standardInput = input
        child.standardOutput = output
        do { try child.run() } catch { fail("Não foi possível iniciar o serviço local."); return }
        process = child
        commands = input.fileHandleForWriting
        render()
        message.stringValue = "Abrindo a sala…"
        let timer = Timer(timeInterval:0.5,repeats:true) { [weak self, weak child] _ in
            guard let self, let child, self.process === child else { return }
            _ = self.checkRoom()
        }
        watch = timer
        RunLoop.main.add(timer,forMode:.common)
        DispatchQueue.global().async {
            var buffer = Data()
            while true {
                let chunk = output.fileHandleForReading.availableData
                if chunk.isEmpty { break }
                buffer.append(chunk)
                while let end = buffer.firstIndex(of:10) {
                    let line = String(decoding:buffer[..<end],as:UTF8.self)
                    buffer.removeSubrange(...end)
                    DispatchQueue.main.async { if self.process === child { self.event(line) } }
                }
            }
            child.waitUntilExit()
            DispatchQueue.main.async {
                guard self.process === child, self.checkRoom() else { return }
                self.stop()
                if child.terminationStatus == 0 { self.message.stringValue = "Sala encerrada." }
                else { self.fail("Não foi possível manter a sala. Confira o acesso à tela, os registros e as portas 4343 e 4344.") }
            }
        }
    }
    private func event(_ line: String) {
        let parts = line.split(separator:" ").map(String.init)
        guard let event = parts.first else { return }
        let id = parts.count > 1 ? parts[1] : ""
        switch event {
        case "slot": ready.insert(id)
        case "joined":
            guard !revoking.contains(id), !revoked.contains(id) else { return }
            removed.remove(id)
            joined.insert(id)
        case "left","revoked","capacity":
            if event == "revoked" {
                revoking.remove(id)
                revoked.insert(id)
            }
            joined.remove(id)
            removed.insert(id)
            if owner == id { owner = "" }
        case "controller":
            guard let row = slots.first(where:{ device($0)?.id == id }), canGrant(row) else { return }
            owner = id
        case "observer-only": owner = ""
        case "denied": fail("Esse aparelho não pode receber o controle."); return
        default: return
        }
        if ready.count == participants.count {
            message.stringValue = "Sala aberta em \(address) · \(joined.count) de \(participants.count) conectados.\nAbra o Stream no aparelho registrado e escolha este Mac."
            message.textColor = .secondaryLabelColor
        }
        render()
    }
}
