import Cocoa

// Telas do Cliente (UI 1): moldura da janela, páginas, busca e folha do PIN.
// O estado e a lógica de conexão ficam em Client.swift.
extension Client {
    // MARK: - Moldura

    func buildShell() {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.2.1"
        let sidebar = Sidebar(version: version)
        sidebar.onSelect = { [weak self] in self?.showSection($0) }
        self.sidebar = sidebar

        hostPanel.embed(in: shell, ownerWindow: window)
        hostScroll.documentView = hostPanel.page

        let search = Btn.icon("magnifyingglass", "Buscar (⌘K ou /)", target: self, action: #selector(openPalette))
        let theme = Btn.icon("moon", "Alternar tema", target: self, action: #selector(toggleTheme))
        themeButton = theme
        let topBar = TopBar(pill: hostPanel.permissionsButton, pause: hostPanel.pauseButton, search: search, theme: theme)
        self.topBar = topBar
        hostPanel.requestPermissionGuide = { [weak self] in self?.openPermissionSettings() }
        hostPanel.guideSettings = { [weak self] url in
            self?.permissionGuide.follow(url == HostPanel.screenCaptureSettingsURL ? .screen : .control)
        }
        hostPanel.onPillClick = { [weak self] in
            guard let self else { return }
            if self.hostPanel.hasMissingPermissions {
                self.openPermissionSettings()
            } else if self.section == .host {
                self.hostPanel.togglePermissions()
            } else {
                self.hostPanel.showPermissionsCard()
                self.showSection(.host)
            }
        }

        let logs = LogsPage(diagnostics: diagnostics, defaults: defaults)
        logs.onDebugChange = { [weak self] enabled in
            guard let self else { return }
            self.debugLogsOption.state = enabled ? .on : .off
            self.savePersistedClientSettings()
        }
        logsPage = logs

        for scroll in [clientScroll, hostScroll, sessionScroll, settingsScroll, logsScroll] {
            scroll.drawsBackground = false
            scroll.hasVerticalScroller = true
            scroll.autohidesScrollers = true
        }
        clientScroll.documentView = clientDoc
        sessionScroll.documentView = sessionDoc
        logsScroll.documentView = logs.view

        settingsScopeTabs.fillEqually = true
        settingsScopeTabs.selectedSegment = 0
        settingsScopeTabs.onChange = { [weak self] index in
            guard let self else { return }
            self.settingsScope = index
            self.settingsCategory = 0
            self.layoutSettingsPage()
        }
        settingsContainer.addSubview(settingsRail)
        settingsContainer.addSubview(settingsScroll)

        for view in [sidebar, topBar, clientScroll, hostScroll, sessionScroll, settingsContainer, logsScroll] as [NSView] {
            shell.addSubview(view)
        }
        shell.onResize = { [weak self] in self?.layoutShell() }
        shell.onAppearance = { [weak self] in
            DispatchQueue.main.async { self?.refreshAll() }
        }
        layoutShell()
        installShortcuts()
    }

    func layoutShell() {
        let size = shell.bounds.size
        sidebar?.frame = NSRect(x: 0, y: 0, width: Layout.sidebar, height: size.height)
        topBar?.frame = NSRect(x: Layout.sidebar, y: 0, width: size.width - Layout.sidebar, height: Layout.topBar)
        let body = NSRect(x: Layout.sidebar, y: Layout.topBar, width: size.width - Layout.sidebar, height: size.height - Layout.topBar)
        for view in [clientScroll, hostScroll, sessionScroll, settingsContainer, logsScroll] as [NSView] { view.frame = body }
        refreshAll()
    }

    func showSection(_ next: AppSection) {
        section = next
        clientScroll.isHidden = next != .client
        hostScroll.isHidden = next != .host
        sessionScroll.isHidden = next != .session
        settingsContainer.isHidden = next != .settings
        logsScroll.isHidden = next != .logs
        hostPanel.setSettingsVisible(next == .settings && settingsScope == 1)
        if next == .logs { logsPage?.reload() }
        refreshAll()
        switch next {
        case .client: clientScroll.documentView?.scroll(.zero)
        case .host: hostScroll.documentView?.scroll(.zero)
        case .session: sessionScroll.documentView?.scroll(.zero)
        case .logs: logsScroll.documentView?.scroll(.zero)
        case .settings: settingsScroll.documentView?.scroll(.zero)
        }
    }

    // Redesenha tudo, inclusive as páginas que só mudam de forma em certas ocasiões.
    func refreshAll() {
        settingsSignature = ""
        refreshChrome()
        guard uiBuilt, sidebar != nil else { return }
        if section == .host { layoutHostPage() }
    }

    func layoutHostPage() {
        hostPanel.page.setFrameSize(NSSize(width: hostScroll.contentSize.width, height: hostScroll.contentSize.height))
        hostPanel.layoutPage()
    }

    func refreshChrome() {
        guard uiBuilt else { return }
        updateHints()
        syncNumericControls()
        copyLastErrorButton.isEnabled = !lastErrorSummary.isEmpty || !lastErrorLine.isEmpty
        updateShellState()
        switch section {
        case .client: rebuildClientHome()
        case .session: rebuildSessionPage()
        case .settings: layoutSettingsPageIfNeeded()
        case .logs: layoutLogsPage()
        case .host: break
        }
        syncPinSheet()
    }

    private func updateShellState() {
        guard let sidebar else { return }
        let sessionTone: Tone? = process != nil ? (isConnected ? .ok : .info)
            : (activeFeedback != nil ? .err : (hostPanel.isStreaming ? .info : nil))
        let hostTone: Tone? = hostPanel.hasMissingPermissions || hostPanel.hasHostAlert || hostPanel.hasPendingRequest ? .warn : nil
        sidebar.update(selected: section, session: sessionTone, host: hostTone)
        topBar?.title.stringValue = section.title
        let dark = ThemeToken.isDark(window.effectiveAppearance)
        themeButton?.symbolName = dark ? "sun.max" : "moon"
        themeButton?.toolTip = dark ? "Usar tema claro" : "Usar tema escuro"
        NSApp.dockTile.badgeLabel = hostPanel.hasMissingPermissions ? "!" : nil
    }

    private func updateHints() {
        switch selectedDisplayTargetKey() {
        case "virtual":
            displayTargetHint.stringValue = "Cria um monitor virtual isolado no Host com a resolução escolhida (não mexe na tela física)."
        case "host_match":
            displayTargetHint.stringValue = "Ajusta temporariamente o monitor físico do Host (Windows) e restaura ao sair."
        default:
            displayTargetHint.stringValue = "Usa o monitor físico atual do Host e faz escala automática se necessário."
        }
        let eff = effectiveResolution()
        scaleValueLabel.stringValue = eff.w == 0 ? "Segue a resolução do Host"
            : "Saída: \(eff.w)×\(eff.h) (\(eff.ar))"
        let kbps = autoBitrateOption.state == .on ? recommendedBitrateKbps() : manualBitrateKbps
        bitrateValueLabel.stringValue = autoBitrateOption.state == .off
            ? (fixedRateOption.state == .on ? "Fixo: \(formatMbps(kbps))" : "Máximo: \(formatMbps(kbps))")
            : eff.w == 0 ? "Automático: o Host calcula pela tela dele" : "Automático: \(formatMbps(kbps))"
        videoSummaryLabel.stringValue = clientVideoSummary()
        sessionModeHint.stringValue = hint("client.sessionMode", sessionModeControl.selectedSegment == 1
            ? "O Host prepara o vídeo para responder mais rápido." : "O Host cuida mais da imagem parada.")!
        mouseModeHint.stringValue = hint("client.pointerMode",
            "Automático segue este Mac e só muda quando um jogo captura o mouse. Ctrl+Alt+Shift: Z libera, M alterna.")!

        let key = selectedShortcutCaptureKey()
        let needsAccess = key != "never" && !accessibilityGranted()
        shortcutAccessButton.isHidden = !needsAccess
        if key == "never" {
            shortcutCaptureHint.stringValue = "Atalhos do sistema ficam no Mac (Ctrl+Alt+Shift+K alterna)."
        } else if needsAccess {
            shortcutCaptureHint.stringValue = "Atalhos do Mac já ativos; Acessibilidade ajuda com apps como AltTab."
        } else if key == "always" {
            shortcutCaptureHint.stringValue = "Passa Cmd+Tab, Spotlight e atalhos ao Host (K alterna; Z pausa)."
        } else {
            shortcutCaptureHint.stringValue = "Atalhos passam ao Host em tela cheia (Ctrl+Alt+Shift+K alterna)."
        }
    }

    func syncNumericControls() {
        let scale = Int((scaleSlider.doubleValue / 5.0).rounded()) * 5
        let fps = selectedFps()
        let auto = autoBitrateOption.state == .on
        let kbps = auto ? recommendedBitrateKbps() : manualBitrateKbps
        if !isEditingTextField(scaleNumberField) { scaleNumberField.stringValue = String(scale) }
        if !isEditingTextField(customFpsField) { customFpsField.stringValue = String(fps) }
        if !isEditingTextField(bitrateNumberField) { bitrateNumberField.stringValue = mbpsText(kbps) }
        fpsSlider.doubleValue = Double(fps)
        if auto { bitrateSlider.doubleValue = max(0.5, min(500, Double(kbps) / 1000.0)) }
        scaleResetButton.isHidden = scale == 100
        fpsResetButton.isHidden = fps == 60
        bitrateResetButton.isHidden = auto
        fixedRateOption.isEnabled = !auto
        codecPopup.isEnabled = !profiles.isFixed("client.codec")
        yuv444Option.isEnabled = !profiles.isFixed("client.yuv444")
        vsyncOption.isEnabled = !profiles.isFixed("client.vsync")
        sessionModeControl.isEnabled = !profiles.isFixed("client.sessionMode")
        mouseModeControl.isEnabled = !profiles.isFixed("client.pointerMode")
        macShortcutsOption.isEnabled = commandAsControlOption.state == .on
    }

    func mbpsText(_ kbps: Int) -> String {
        let text = kbps % 1000 == 0 ? String(kbps / 1000) : String(format: "%.1f", Double(kbps) / 1000.0)
        return text.replacingOccurrences(of: ".", with: ",")
    }

    // MARK: - Tema

    func applyStoredTheme() {
        let stored = defaults.string(forKey: "ui.theme")
        NSApp.appearance = stored.flatMap { NSAppearance(named: $0 == "dark" ? .darkAqua : .aqua) }
    }

    @objc func toggleTheme() {
        let dark = ThemeToken.isDark(window.effectiveAppearance)
        defaults.set(dark ? "light" : "dark", forKey: "ui.theme")
        applyStoredTheme()
        refreshAll()
    }

    // MARK: - Alertas comuns

    private func toggleDetail(_ key: String) {
        if openDetails.remove(key) == nil { openDetails.insert(key) }
        refreshAll()
    }

    private func reportButtons(_ key: String, _ text: String) -> [NSButton] {
        let copy = Btn(copiedKey == key ? "Copiado" : "Copiar relatório", .ghost, .small,
                       symbol: copiedKey == key ? "checkmark" : "doc.on.doc", onClick: { [weak self] in
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(StreamLogStore.redact(text), forType: .string)
            self?.flashCopied(key)
        })
        copy.reserve = ["Copiar relatório"]
        let logs = Btn("Abrir logs", .ghost, .small, symbol: "terminal", onClick: { [weak self] in
            self?.showSection(.logs)
        })
        return [copy, logs]
    }

    private func flashCopied(_ key: String) {
        copiedKey = key
        refreshAll()
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) { [weak self] in
            guard let self, self.copiedKey == key else { return }
            self.copiedKey = nil
            self.refreshAll()
        }
    }

    func openPermissionSettings() {
        permissionGuide.present(in: window, host: hostPanel)
    }

    func recheckHostPermissions() {
        hostPanel.recheckPermissions()
        let missing = hostPanel.hasMissingPermissions
        refreshAll()
        Toast.show(missing ? hostPanel.permissionTitle : "Permissões liberadas.", in: window)
    }

    // Falta de permissão fica visível em todas as páginas.
    private func addPermissionAlert(to parent: NSView, x: CGFloat, y: CGFloat, width: CGFloat) -> CGFloat {
        guard hostPanel.hasMissingPermissions else { return 0 }
        var spec = AlertCardSpec(tone: hostPanel.permissionTone, title: hostPanel.permissionTitle, code: hostPanel.permissionCode)
        spec.body = hostPanel.permissionConsequence
        spec.actions = [
            Btn("Configurar", .primary, .small, onClick: { [weak self] in self?.openPermissionSettings() }),
            Btn("Reverificar", .normal, .small, onClick: { [weak self] in self?.recheckHostPermissions() })
        ]
        spec.detail = hostPanel.permissionTrace
        spec.detailNote = hostPanel.permissionStep
        spec.detailButtons = reportButtons("permission", hostPanel.permissionReportText)
        spec.expanded = openDetails.contains("permission")
        spec.onToggle = { [weak self] in self?.toggleDetail("permission") }
        return AlertCard.add(spec, to: parent, x: x, y: y, width: width) + 12
    }

    private func addConnectionAlerts(to parent: NSView, x: CGFloat, y start: CGFloat, width: CGFloat) -> CGFloat {
        var y = start
        if hostPanel.hasHostAlert {
            var spec = AlertCardSpec(tone: hostPanel.hostAlertIsError ? .err : .warn, title: "Problema neste Mac (Host)")
            spec.body = hostPanel.hostAlertMessage
            spec.actions = [Btn("Ver em Este Mac", .normal, .small, onClick: { [weak self] in self?.showSection(.host) })]
            spec.onClose = { [weak self] in self?.hostPanel.dismissHostAlert() }
            y += AlertCard.add(spec, to: parent, x: x, y: y, width: width) + 12
        }
        if let warning = activeWarning {
            var spec = AlertCardSpec(tone: .warn, title: warning.title, code: warning.code)
            spec.body = warning.guidance
            spec.onClose = { [weak self] in self?.dismissWarningBanner() }
            y += AlertCard.add(spec, to: parent, x: x, y: y, width: width) + 12
        }
        if let feedback = activeFeedback {
            var spec = AlertCardSpec(tone: feedback.kind == .error ? .err : .warn, title: feedback.title, code: feedback.code)
            spec.body = feedback.guidance
            if let action = feedback.primaryAction {
                spec.actions.append(Btn(Self.actionTitle(action), .primary, .small, onClick: { [weak self] in
                    self?.performFeedbackAction(action)
                }))
            }
            if let action = feedback.secondaryAction, action != .openLogs {
                spec.actions.append(Btn(Self.actionTitle(action), .normal, .small, onClick: { [weak self] in
                    self?.performFeedbackAction(action)
                }))
            }
            let trace = feedback.technicalDetail.trimmingCharacters(in: .whitespacesAndNewlines)
            spec.detail = trace.isEmpty ? "código: \(feedback.code)" : trace
            spec.detailButtons = reportButtons("feedback", Self.formattedErrorText(feedback) + "\nCódigo: \(feedback.code)")
            spec.expanded = openDetails.contains("feedback")
            spec.onToggle = { [weak self] in self?.toggleDetail("feedback") }
            spec.onClose = { [weak self] in self?.dismissFeedback() }
            y += AlertCard.add(spec, to: parent, x: x, y: y, width: width) + 12
        } else if process == nil, let retry {
            var spec = AlertCardSpec(tone: .info, title: status.stringValue.isEmpty ? "A última sessão pode ser retomada" : status.stringValue)
            spec.body = "Destino: \(retry.endpoint)"
            spec.actions = [Btn("Reconectar", .primary, .small, onClick: { [weak self] in self?.sessionBannerAction() })]
            y += AlertCard.add(spec, to: parent, x: x, y: y, width: width) + 12
        } else if process == nil, lastStatusIsError, !lastStatusMessage.isEmpty {
            var spec = AlertCardSpec(tone: .err, title: "Não foi possível conectar")
            spec.body = lastStatusMessage
            if !detail.stringValue.isEmpty { spec.detail = detail.stringValue }
            spec.detailButtons = reportButtons("status", lastStatusMessage + "\n" + detail.stringValue)
            spec.expanded = openDetails.contains("status")
            if spec.detail != nil { spec.onToggle = { [weak self] in self?.toggleDetail("status") } }
            spec.onClose = { [weak self] in self?.dismissFeedback() }
            y += AlertCard.add(spec, to: parent, x: x, y: y, width: width) + 12
        }
        return y - start
    }

    // MARK: - Passo a passo da conexão

    var isConnected: Bool { process != nil && (stage == "connected" || stage == "video-ready") }

    func connectionName() -> String {
        if let endpoint = activeEndpoint ?? retry?.endpoint {
            if let saved = savedDevices.devices.first(where: { $0.endpoint == endpoint }) { return saved.title }
            if let found = discoveredHosts.first(where: { StreamAddress($0)?.endpoint == endpoint }),
               let name = discoveredNames[found] { return name }
        }
        return ip.stringValue
    }

    private static let steps = ["Procurando computador", "Conectando (UDP 4343)", "Autenticando",
                                "Negociando vídeo e captura", "Aguardando primeiro quadro"]

    private func addStepper(to parent: NSView, x: CGFloat, y: CGFloat, width: CGFloat) -> CGFloat {
        let step = Self.connectionStageInfo(for: stage).step
        var cy = y
        let cancel = Btn("Cancelar", .normal, .small, onClick: { [weak self] in self?.sessionBannerAction() })
        let cancelW = cancel.intrinsicContentSize.width
        cancel.frame = NSRect(x: x + width - cancelW, y: cy, width: cancelW, height: 26)
        parent.addSubview(cancel)
        let elapsed = UI.label(elapsedText, 11, .medium, Theme.muted.color)
        elapsed.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        elapsed.alignment = .right
        elapsed.frame = NSRect(x: cancel.frame.minX - 52, y: cy + 5, width: 44, height: 16)
        parent.addSubview(elapsed)
        elapsedLabels.add(elapsed)
        let head = UI.label("Conectando a \(connectionName())", 13, .bold)
        head.frame = NSRect(x: x, y: cy + 4, width: width - cancelW - 62, height: 18)
        parent.addSubview(head)
        cy += 34

        var sx = x
        for (index, name) in Self.steps.enumerated() {
            let number = index + 1
            let text = "\(number). \(name)"
            let font = UI.font(12, number == step ? .semibold : .regular)
            let itemW = 20 + 7 + UI.width(text, font) + 6
            if sx + itemW > x + width, sx > x {
                sx = x
                cy += 26
            }
            let done = number < step
            let circle = Surface(frame: NSRect(x: sx, y: cy, width: 20, height: 20),
                                 fill: done ? Theme.ok.color : nil,
                                 border: done ? Theme.ok.color : (number == step ? nil : Theme.line.color), radius: 10)
            parent.addSubview(circle)
            if number == step {
                let spinner = NSProgressIndicator(frame: NSRect(x: sx + 2, y: cy + 2, width: 16, height: 16))
                spinner.style = .spinning
                spinner.controlSize = .small
                parent.addSubview(spinner)
                spinner.startAnimation(nil)
            } else {
                let mark = UI.label(done ? "✓" : String(number), 10.5, .bold, done ? Theme.canvas.color : Theme.muted.color)
                mark.alignment = .center
                mark.frame = NSRect(x: sx, y: cy + 3, width: 20, height: 14)
                parent.addSubview(mark)
            }
            let label = UI.label(text, 12, number == step ? .semibold : .regular,
                                 number <= step ? Theme.text.color : Theme.muted.color)
            label.frame = NSRect(x: sx + 27, y: cy + 2, width: UI.width(text, font) + 6, height: 16)
            parent.addSubview(label)
            sx += itemW + 14
        }
        cy += 28
        parent.addSubview(Surface(frame: NSRect(x: x, y: cy, width: width, height: 3), fill: Theme.line.color, radius: 1.5))
        let progress = CGFloat(step - 1) * 0.2 + 0.12
        parent.addSubview(Surface(frame: NSRect(x: x, y: cy, width: width * progress, height: 3), fill: Theme.accent.color, radius: 1.5))
        cy += 10

        // O PIN também fica aqui, caso a folha tenha sido fechada.
        if !comparison.isHidden {
            let pin = UI.label("PIN de pareamento: \(comparison.stringValue)", 15, .semibold)
            pin.font = .monospacedDigitSystemFont(ofSize: 15, weight: .semibold)
            pin.frame = NSRect(x: x, y: cy + 3, width: min(width - 90, 300), height: 20)
            parent.addSubview(pin)
            let copy = copyPinButton()
            copy.frame = NSRect(x: pin.frame.maxX + 8, y: cy, width: copy.intrinsicContentSize.width, height: 26)
            parent.addSubview(copy)
            cy += 32
        }
        if !detail.stringValue.isEmpty {
            let height = UI.height(detail.stringValue, UI.font(11.5), width: width)
            let notes = UI.wrapping(detail.stringValue, 11.5, .regular, Theme.muted.color)
            notes.frame = NSRect(x: x, y: cy, width: width, height: height)
            parent.addSubview(notes)
            cy += height + 4
        }
        return cy - y
    }

    private func copyPinButton() -> Btn {
        let button = Btn("Copiar", .normal, .small, onClick: {})
        button.reserve = ["Copiar", "Copiado"]
        button.onClick = { [weak self, weak button] in
            guard let self else { return }
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(self.comparison.stringValue.filter(\.isNumber), forType: .string)
            button?.title = "Copiado"
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) { button?.title = "Copiar" }
        }
        return button
    }

    private func addConnectedLine(to parent: NSView, x: CGFloat, y: CGFloat, width: CGFloat) -> CGFloat {
        var parts = ["O vídeo aparece na janela do player."]
        if !detail.stringValue.isEmpty { parts.append(detail.stringValue) }
        let text = parts.joined(separator: " ")
        let height = UI.height(text, UI.font(11.5), width: width)
        let label = UI.wrapping(text, 11.5, .regular, Theme.muted.color)
        label.frame = NSRect(x: x, y: y, width: width, height: height)
        parent.addSubview(label)
        guard relayed else { return height }
        let warning = UI.label("Conexão retransmitida: mais atraso", 11.5, .semibold, Theme.warn.color)
        warning.frame = NSRect(x: x, y: y + height + 4, width: width, height: 16)
        parent.addSubview(warning)
        return height + 20
    }

    // MARK: - Página Cliente

    func ensureHomeContainersMounted() {
        guard !homeContainersMounted else { return }
        homeContainersMounted = true
        clientDoc.addSubview(mainColumn)

        ip.font = UI.mono(12.5)
        ip.placeholderString = "Ex.: 192.168.1.50 ou 100.x.y.z"
        ip.setAccessibilityLabel("Endereço IP do Host")
        hostPasswordField.font = UI.mono(12.5)
        hostPasswordField.placeholderString = "Senha permanente do Host"
        hostPasswordField.setAccessibilityLabel("Senha permanente do Host")
        manualConnectButton.reserve = ["Conectar", "Ocupado"]

        for view in [manualTitleLabel, ip, manualConnectButton, recentLabel, useHostPassword, hostPasswordField] as [NSView] {
            manualConnectCard.addSubview(view)
        }
        clientDoc.addSubview(manualConnectCard)

        for view in [profileTitleLabel, profileNote, newProfileButton, videoSummaryLabel, adjustVideoButton] as [NSView] {
            quickProfileCard.addSubview(view)
        }
        clientDoc.addSubview(quickProfileCard)
    }

    func rebuildClientHome() {
        guard uiBuilt else { return }
        ensureHomeContainersMounted()
        mainColumn.subviews.forEach { $0.removeFromSuperview() }

        let width = max(480, clientScroll.contentSize.width)
        let pad: CGFloat = 16
        let inspector: CGFloat = 312
        let twoColumns = width >= 760
        let mainW = twoColumns ? width - pad * 3 - inspector : width - pad * 2
        let mainH = layoutClientMain(width: mainW)
        mainColumn.frame = NSRect(x: pad, y: pad, width: mainW, height: mainH)

        let sideX = twoColumns ? pad * 2 + mainW : pad
        let sideW = twoColumns ? inspector : mainW
        var sideY = twoColumns ? pad : pad + mainH + 14
        sideY += layoutProfileCard(x: sideX, y: sideY, width: sideW) + 14
        sideY += layoutManualCard(x: sideX, y: sideY, width: sideW)

        let total = max(pad + mainH, sideY) + pad
        clientDoc.setFrameSize(NSSize(width: width, height: max(clientScroll.contentSize.height, total)))
    }

    private func layoutProfileCard(x: CGFloat, y: CGFloat, width: CGFloat) -> CGFloat {
        profileTitleLabel.frame = NSRect(x: 13, y: 12, width: width - 26, height: 18)
        var cy = layoutProfileRows(y: 36, width: width) + 6

        newProfileButton.isEnabled = profiles.custom.count < ProfileStore.maxProfiles
        newProfileButton.toolTip = newProfileButton.isEnabled ? "Copia os ajustes de agora para um perfil seu"
            : "Limite de \(ProfileStore.maxProfiles) perfis. Exclua um para criar outro."
        quickProfileCard.addSubview(newProfileButton)
        newProfileButton.frame = NSRect(x: 13, y: cy, width: newProfileButton.intrinsicContentSize.width, height: 26)
        let buttonW = adjustVideoButton.intrinsicContentSize.width
        adjustVideoButton.frame = NSRect(x: newProfileButton.frame.maxX + 6, y: cy, width: buttonW, height: 26)
        cy += 34

        let late = process != nil && sessionProfile != profiles.activeID
        profileNote.isHidden = !late
        if late {
            profileNote.stringValue = "A sessão aberta usa outro perfil. Este vale na próxima conexão."
            let noteH = UI.height(profileNote.stringValue, UI.font(11.5, .medium), width: width - 26)
            profileNote.frame = NSRect(x: 13, y: cy, width: width - 26, height: noteH)
            cy += noteH + 6
        }
        videoSummaryLabel.stringValue = clientVideoSummary()
        let summaryH = UI.height(videoSummaryLabel.stringValue, UI.font(11.5), width: width - 26)
        videoSummaryLabel.frame = NSRect(x: 13, y: cy, width: width - 26, height: summaryH)
        cy += summaryH + 12
        quickProfileCard.frame = NSRect(x: x, y: y, width: width, height: cy)
        return cy
    }

    private func customProfileDetail(_ profile: CustomProfile) -> String {
        let sharp = profile.values["client.yuv444"] as? Bool == true
        let mouse = profile.values["client.pointerMode"] as? String ?? "auto"
        return (sharp ? "Texto nítido" : "Texto comum") + " · "
            + (mouse == "auto" ? "mouse automático" : (mouse == "absolute" ? "mouse de desktop" : "mouse de jogo"))
    }

    // As linhas só são refeitas quando mudam: a busca na rede atualiza a página e não pode levar um clique junto.
    private func layoutProfileRows(y: CGFloat, width: CGFloat) -> CGFloat {
        let rowH: CGFloat = 42
        let total = CGFloat(ReadyProfile.all.count + profiles.custom.count) * (rowH + 2) + (profiles.custom.isEmpty ? 0 : 22)
        let signature = "\(profiles.activeID)|\(Int(width))|" + profiles.custom.map { "\($0.id)=\($0.name)=\(customProfileDetail($0))" }.joined(separator: "|")
        guard signature != profileSignature else { return y + total }
        profileSignature = signature
        profileViews.forEach { $0.removeFromSuperview() }
        profileViews = []
        var cy = y
        func add(_ view: NSView) {
            quickProfileCard.addSubview(view)
            profileViews.append(view)
        }
        func row(_ id: String, _ name: String, _ detail: String, _ symbol: String, trailing: CGFloat) {
            let button = ProfileButton(name: name, detail: detail, symbol: symbol) { [weak self] in self?.chooseProfile(id) }
            button.trailing = trailing
            button.selected = id == profiles.activeID
            button.frame = NSRect(x: 8, y: cy, width: width - 16, height: rowH)
            add(button)
        }
        for profile in ReadyProfile.all {
            row(profile.id, profile.title, profile.detail, profile.symbol, trailing: 8)
            cy += rowH + 2
        }
        guard !profiles.custom.isEmpty else { return cy }
        let heading = UI.label("Personalizados", 11.5, .regular, Theme.muted.color)
        heading.frame = NSRect(x: 13, y: cy + 5, width: width - 26, height: 16)
        add(heading)
        cy += 22
        for profile in profiles.custom {
            row(profile.id, profile.name, customProfileDetail(profile), "slider.horizontal.3", trailing: 66)
            let edit = Btn.icon("pencil", "Renomear \(profile.name)", size: 13, onClick: { [weak self] in self?.renameProfile(profile.id) })
            let drop = Btn.icon("trash", "Excluir \(profile.name)", size: 13, onClick: { [weak self] in self?.deleteProfile(profile.id) })
            edit.frame = NSRect(x: width - 70, y: cy + 7, width: 28, height: 28)
            drop.frame = NSRect(x: width - 40, y: cy + 7, width: 28, height: 28)
            add(edit)
            add(drop)
            cy += rowH + 2
        }
        return cy
    }

    // O cartão é persistente: o campo de IP não perde o foco quando a lista se atualiza.
    private func layoutManualCard(x: CGFloat, y: CGFloat, width: CGFloat) -> CGFloat {
        manualTitleLabel.frame = NSRect(x: 13, y: 12, width: width - 26, height: 18)
        manualConnectButton.title = process != nil ? "Ocupado" : "Conectar"
        manualConnectButton.isEnabled = process == nil && !awaitingPermission
        let buttonW = manualConnectButton.intrinsicContentSize.width
        manualConnectButton.frame = NSRect(x: width - 13 - buttonW, y: 38, width: buttonW, height: 30)
        ip.frame = NSRect(x: 13, y: 40, width: width - 26 - buttonW - 8, height: 26)
        ip.isEnabled = process == nil
        var cy: CGFloat = 76

        recentChips.forEach { $0.removeFromSuperview() }
        recentChips = []
        let recents = Array(savedDevices.mergedAddresses(nearby: discoveredHosts).prefix(3))
        recentLabel.isHidden = recents.isEmpty
        if !recents.isEmpty {
            recentLabel.frame = NSRect(x: 13, y: cy + 5, width: 56, height: 16)
            var cx: CGFloat = 73
            for address in recents {
                let chip = Btn(address, .ghost, .small, onClick: { [weak self] in
                    guard let self, self.process == nil else { return }
                    self.ip.stringValue = address
                    self.destinationChanged()
                })
                let chipW = min(chip.intrinsicContentSize.width - 8, width - 26)
                if cx + chipW > width - 13, cx > 73 {
                    cx = 73
                    cy += 30
                }
                chip.frame = NSRect(x: cx, y: cy, width: chipW, height: 26)
                chip.isEnabled = process == nil
                manualConnectCard.addSubview(chip)
                recentChips.append(chip)
                cx += chipW + 6
            }
            cy += 34
        }
        useHostPassword.frame = NSRect(x: 13, y: cy, width: width - 26, height: 20)
        useHostPassword.isEnabled = process == nil
        cy += 26
        let secret = useHostPassword.state == .on
        hostPasswordField.isHidden = !secret
        hostPasswordField.isEnabled = process == nil
        if secret {
            hostPasswordField.frame = NSRect(x: 13, y: cy + 2, width: width - 26, height: 28)
            cy += 36
        }
        cy += 7
        manualConnectCard.frame = NSRect(x: x, y: y, width: width, height: cy)
        return cy
    }

    private func sectionRow(_ text: String, y: CGFloat, width: CGFloat) {
        let header = UI.sectionHeader(text)
        header.frame = NSRect(x: 4, y: y + 6, width: width - 8, height: 15)
        mainColumn.addSubview(header)
    }

    private func layoutClientMain(width w: CGFloat) -> CGFloat {
        var y: CGFloat = 0
        y += addPermissionAlert(to: mainColumn, x: 0, y: y, width: w)

        if hostPanel.hasPendingRequest {
            let banner = Surface(frame: NSRect(x: 0, y: y, width: w, height: 46), fill: Theme.accent.alpha(0.12),
                                 border: Theme.accent.alpha(0.5), radius: Theme.radius)
            mainColumn.addSubview(banner)
            let label = UI.label("Pedido de pareamento recebido neste Mac.", 13, .semibold)
            label.frame = NSRect(x: 13, y: y + 14, width: w - 160, height: 18)
            mainColumn.addSubview(label)
            let jump = Btn("Digitar PIN →", .primary, .small, onClick: { [weak self] in self?.jumpToHostPin() })
            let jumpW = jump.intrinsicContentSize.width
            jump.frame = NSRect(x: w - 13 - jumpW, y: y + 10, width: jumpW, height: 26)
            mainColumn.addSubview(jump)
            y += 58
        }
        y += addConnectionAlerts(to: mainColumn, x: 0, y: y, width: w)

        // O passo a passo aparece sob a linha que está conectando; sem linha, no topo.
        let saved = savedDevices.devices
        let unseen = unseenDiscoveredHosts()
        let savedAnchor = process != nil && saved.contains { $0.endpoint == activeEndpoint }
        let foundAnchor = process != nil && !savedAnchor && unseen.contains { StreamAddress($0)?.endpoint == activeEndpoint }
        if process != nil && !savedAnchor && !foundAnchor {
            let card = UI.card(.zero)
            mainColumn.addSubview(card)
            var used: CGFloat = 0
            if isConnected {
                let title = UI.label("Conectado a \(connectionName())", 13, .bold, Theme.ok.color)
                title.frame = NSRect(x: 13, y: y + 15, width: w - 150, height: 18)
                mainColumn.addSubview(title)
                let off = Btn("Desconectar", .danger, .small, onClick: { [weak self] in self?.sessionBannerAction() })
                let offW = off.intrinsicContentSize.width
                off.frame = NSRect(x: w - 13 - offW, y: y + 11, width: offW, height: 26)
                mainColumn.addSubview(off)
                used = 42 + addConnectedLine(to: mainColumn, x: 13, y: y + 42, width: w - 26)
            } else {
                used = 11 + addStepper(to: mainColumn, x: 13, y: y + 11, width: w - 26)
            }
            card.frame = NSRect(x: 0, y: y, width: w, height: used + 10)
            y += used + 22
        }

        sectionRow("Meus Computadores", y: y, width: w)
        let online = saved.filter { dev in
            deviceStatuses[dev.endpoint]?.online == true ||
            discoveredHosts.contains(where: { StreamAddress($0)?.endpoint == dev.endpoint })
        }.count
        let summary: String
        if saved.isEmpty { summary = "Nenhum salvo" }
        else if probing && !initialProbeDone { summary = "Verificando \(saved.count)…" }
        else { summary = "\(online) online · \(saved.count) \(saved.count == 1 ? "salvo" : "salvos")" }
        scanButton.title = scanning ? "Atualizando" : "Atualizar"
        scanButton.reserve = ["Atualizar", "Atualizando"]
        scanButton.isEnabled = process == nil && !scanning
        let scanW = scanButton.intrinsicContentSize.width
        scanButton.frame = NSRect(x: w - scanW, y: y, width: scanW, height: 26)
        mainColumn.addSubview(scanButton)
        let count = UI.label(summary, 11.5, .medium, online > 0 ? Theme.ok.color : Theme.muted.color)
        count.alignment = .right
        count.frame = NSRect(x: w - scanW - 190, y: y + 5, width: 182, height: 16)
        mainColumn.addSubview(count)
        y += 34

        let savedCard = UI.card(.zero)
        mainColumn.addSubview(savedCard)
        let savedTop = y
        if saved.isEmpty {
            mainColumn.addSubview(UI.icon("desktopcomputer", 20, Theme.muted.color, frame: NSRect(x: 16, y: y + 20, width: 30, height: 30)))
            let title = UI.label("Nenhum computador salvo ainda", 13, .semibold)
            title.frame = NSRect(x: 58, y: y + 14, width: w - 72, height: 18)
            mainColumn.addSubview(title)
            let text = "Pareie com um computador encontrado na rede abaixo ou informe o IP em “Conectar por IP”. Depois ele aparece aqui com o estado ao vivo."
            let height = UI.height(text, UI.font(11.5), width: w - 72)
            let hint = UI.wrapping(text, 11.5, .regular, Theme.muted.color)
            hint.frame = NSRect(x: 58, y: y + 34, width: w - 72, height: height)
            mainColumn.addSubview(hint)
            y += 46 + height
        } else {
            for (index, device) in saved.enumerated() {
                if index > 0 {
                    mainColumn.addSubview(UI.line(NSRect(x: 1, y: y, width: w - 2, height: 1)))
                    y += 1
                }
                y += addSavedRow(device, index: index, y: y, width: w)
            }
        }
        savedCard.frame = NSRect(x: 0, y: savedTop, width: w, height: y - savedTop)
        y += 14

        sectionRow("Encontrados na rede / Tailscale", y: y, width: w)
        y += 28
        let foundCard = UI.card(.zero)
        mainColumn.addSubview(foundCard)
        let foundTop = y
        if unseen.isEmpty {
            let text = scanning ? "Procurando na rede…" : "Nada novo na rede."
            let label = UI.label(text, 13, .regular, Theme.muted.color)
            label.frame = NSRect(x: 13, y: y + 13, width: w - 26, height: 18)
            mainColumn.addSubview(label)
            y += 44
        } else {
            for (index, host) in unseen.enumerated() {
                if index > 0 {
                    mainColumn.addSubview(UI.line(NSRect(x: 1, y: y, width: w - 2, height: 1)))
                    y += 1
                }
                let row = makeDiscoveredHostRowViews(host: host, index: index, x: 0, y: y, width: w)
                row.views.forEach { mainColumn.addSubview($0) }
                y += row.height
                if foundAnchor && StreamAddress(host)?.endpoint == activeEndpoint {
                    if isConnected { y += addConnectedLine(to: mainColumn, x: 56, y: y, width: w - 69) + 10 }
                    else { y += addStepper(to: mainColumn, x: 56, y: y, width: w - 69) + 10 }
                }
            }
        }
        foundCard.frame = NSRect(x: 0, y: foundTop, width: w, height: y - foundTop)
        return y
    }

    private func osTile(x: CGFloat, y: CGFloat, symbol: String, dim: Bool) -> [NSView] {
        [Surface(frame: NSRect(x: x, y: y, width: 34, height: 34), fill: dim ? Theme.panel2.color : Theme.accent.alpha(0.16), radius: 9),
         UI.icon(symbol, 14, dim ? Theme.muted.color : Theme.accent.color, frame: NSRect(x: x + 6, y: y + 6, width: 22, height: 22))]
    }

    private func networkName(_ address: String) -> String {
        if address.contains(":") { return "IPv6" }
        let parts = address.split(separator: ".").compactMap { Int($0) }
        if discoveredViaTailscale[address] == true || (parts.count == 4 && parts[0] == 100 && (64...127).contains(parts[1])) {
            return "Tailscale"
        }
        if let parsed = StreamAddress(address), !parsed.isLocal {
            return "IP público"
        }
        return "LAN"
    }

    private func savedBadge(_ device: SavedDevice) -> (String, Tone) {
        if process != nil && activeEndpoint == device.endpoint {
            return isConnected ? ("Conectado", .ok) : ("Conectando", .info)
        }
        if let probed = deviceStatuses[device.endpoint] {
            if !probed.online { return ("Offline", .mute) }
            return probed.busy ? ("Em sessão", .warn) : ("Online", .ok)
        }
        if discoveredHosts.contains(where: { StreamAddress($0)?.endpoint == device.endpoint }) { return ("Online", .ok) }
        return initialProbeDone ? ("Offline", .mute) : ("Verificando", .mute)
    }

    private func addSavedRow(_ device: SavedDevice, index: Int, y: CGFloat, width w: CGFloat) -> CGFloat {
        let probed = deviceStatuses[device.endpoint]
        let badge = savedBadge(device)
        let busy = process != nil
        let active = busy && activeEndpoint == device.endpoint
        let retrying = !busy && retry?.endpoint == device.endpoint
        let missing = missingPermissions(forHost: device.address, endpoint: device.endpoint)

        osTile(x: 12, y: y + 10, symbol: "desktopcomputer", dim: badge.0 == "Offline" || badge.0 == "Verificando")
            .forEach { mainColumn.addSubview($0) }

        let connect = Btn(active ? (isConnected ? "Desconectar" : "Cancelar") : (retrying ? "Reconectar" : "Conectar"),
                          active ? .danger : .primary, .small, target: self, action: #selector(connectSavedDevice(_:)))
        connect.reserve = ["Conectar", "Desconectar", "Cancelar", "Reconectar"]
        connect.tag = index
        connect.isEnabled = !busy || active
        let connectW = connect.intrinsicContentSize.width
        connect.frame = NSRect(x: w - 12 - connectW, y: y + 14, width: connectW, height: 26)
        mainColumn.addSubview(connect)

        var x = connect.frame.minX - 6
        if device.mac != nil, !busy, badge.0 == "Offline" {
            let wake = Btn("Acordar", .normal, .small, symbol: "power", target: self, action: #selector(wakeSavedDevice(_:)))
            wake.tag = index
            wake.toolTip = "Envia o sinal para este computador ligar"
            let wakeW = wake.intrinsicContentSize.width
            wake.frame = NSRect(x: x - wakeW, y: y + 14, width: wakeW, height: 26)
            mainColumn.addSubview(wake)
            x = wake.frame.minX - 6
        }
        let forget = Btn.icon("trash", "Esquecer computador", size: 12, target: self, action: #selector(forgetSavedDevice(_:)))
        let rename = Btn.icon("pencil", "Renomear computador", size: 12, target: self, action: #selector(renameSavedDevice(_:)))
        let star = Btn.icon(device.favorite ? "star.fill" : "star",
                            device.favorite ? "Remover dos favoritos" : "Favoritar", size: 12,
                            target: self, action: #selector(toggleSavedFavorite(_:)))
        if device.favorite { star.symbolColor = Theme.warn.color }
        forget.isEnabled = !busy
        rename.isEnabled = !busy
        for button in [forget, rename, star] {
            x -= 28
            button.tag = index
            button.frame = NSRect(x: x, y: y + 13, width: 28, height: 28)
            mainColumn.addSubview(button)
        }

        let textX: CGFloat = 56
        let textW = max(60, x - textX - 6)
        var chips = [Chip(badge.0, .badge(badge.1))]
        if !missing.isEmpty {
            let chip = Chip("Permissão pendente", .badge(.warn))
            chip.toolTip = Self.missingPermissionsTooltip(missing)
            chips.append(chip)
        }
        var meta = [networkName(device.address), device.address]
        if let probed {
            if probed.online, let rtt = probed.rtt_ms { meta.append("\(rtt) ms") }
            if probed.virtual_display { meta.append("Monitor Virtual") }
            if probed.has_password { meta.append("Senha") }
        }
        let chipsW = chips.reduce(0) { $0 + $1.frame.width + 6 }
        let inline = textW - chipsW > 90
        let titleW = min(UI.width(device.title, UI.font(13, .semibold)) + 6, inline ? textW - chipsW : textW)
        let title = UI.label(device.title, 13, .semibold)
        title.frame = NSRect(x: textX, y: y + 9, width: titleW, height: 18)
        mainColumn.addSubview(title)

        var height: CGFloat = 54
        var chipX = inline ? title.frame.maxX + 4 : textX
        let chipY = inline ? y + 8 : y + 46
        for chip in chips {
            chip.setFrameOrigin(NSPoint(x: chipX, y: chipY))
            mainColumn.addSubview(chip)
            chipX += chip.frame.width + 6
        }
        if !inline { height += 20 }

        let metaLabel = UI.label(meta.joined(separator: " · "), 11.5, .regular, Theme.muted.color)
        metaLabel.frame = NSRect(x: textX, y: y + 29, width: textW, height: 16)
        metaLabel.toolTip = metaLabel.stringValue
        mainColumn.addSubview(metaLabel)

        if active {
            if isConnected { height += addConnectedLine(to: mainColumn, x: 56, y: y + height, width: w - 69) + 10 }
            else { height += addStepper(to: mainColumn, x: 56, y: y + height, width: w - 69) + 10 }
        }
        return height
    }

    // Linha de um Host encontrado: "Parear com PIN" fica sempre à direita.
    func makeDiscoveredHostRowViews(host: String, index: Int, x: CGFloat, y: CGFloat, width: CGFloat) -> (views: [NSView], height: CGFloat) {
        let hasPassword = discoveredHostHasPassword(host)
        let missing = missingPermissions(forHost: host, endpoint: StreamAddress(host)?.endpoint)
        let enabled = process == nil && !awaitingPermission
        var views = osTile(x: x + 12, y: y + 10, symbol: "desktopcomputer", dim: true)

        let pair = Btn("Parear com PIN", .primary, .small, target: self, action: #selector(pairDiscoveredHost(_:)))
        pair.tag = index
        pair.isEnabled = enabled
        pair.identifier = NSUserInterfaceItemIdentifier("discovered.pair.\(host)")
        let pairW = pair.intrinsicContentSize.width
        pair.frame = NSRect(x: x + width - 12 - pairW, y: y + 14, width: pairW, height: 26)
        views.append(pair)
        var limit = pair.frame.minX - 8

        if hasPassword {
            let entry = Btn("Entrar com senha", .normal, .small, target: self, action: #selector(connectDiscoveredHostWithPassword(_:)))
            entry.tag = index
            entry.isEnabled = enabled
            entry.identifier = NSUserInterfaceItemIdentifier("discovered.password.\(host)")
            let entryW = entry.intrinsicContentSize.width
            entry.frame = NSRect(x: pair.frame.minX - 6 - entryW, y: y + 14, width: entryW, height: 26)
            views.append(entry)
            limit = entry.frame.minX - 8
        }

        let textX = x + 56
        let textW = max(60, limit - textX)
        let title = UI.label(discoveredNames[host] ?? host, 13, .semibold)
        title.frame = NSRect(x: textX, y: y + 9, width: textW, height: 18)
        views.append(title)

        let address = UI.label(host, 11.5, .regular, Theme.muted.color)
        address.font = UI.mono(11.5)
        address.frame = NSRect(x: textX, y: y + 29, width: min(textW, UI.width(host, UI.mono(11.5)) + 6), height: 16)
        views.append(address)

        var chips: [Chip] = [Chip(networkName(host), .tag)]
        if hasPassword { chips.append(Chip("Senha disponível", .tag)) }
        if !missing.isEmpty {
            let chip = Chip("Permissão pendente", .badge(.warn))
            chip.toolTip = Self.missingPermissionsTooltip(missing)
            chips.append(chip)
        }
        var chipX = address.frame.maxX + 4
        var chipY = y + 29
        var height: CGFloat = 54
        for chip in chips {
            if chipX + chip.frame.width > textX + textW {
                chipX = textX
                chipY += 21
                height += 21
            }
            chip.setFrameOrigin(NSPoint(x: chipX, y: chipY))
            views.append(chip)
            chipX += chip.frame.width + 5
        }
        return (views, height)
    }

    // MARK: - Página Sessão

    func rebuildSessionPage() {
        sessionDoc.subviews.forEach { $0.removeFromSuperview() }
        let width = sessionScroll.contentSize.width
        let w = width - 32
        var y: CGFloat = 16
        y += addPermissionAlert(to: sessionDoc, x: 16, y: y, width: w)
        y += addConnectionAlerts(to: sessionDoc, x: 16, y: y, width: w)

        if process != nil {
            let card = UI.card(.zero)
            sessionDoc.addSubview(card)
            let top = y
            if isConnected {
                let title = UI.label("Conectado a \(connectionName())", 15, .bold)
                let titleW = min(UI.width(title.stringValue, UI.font(15, .bold)) + 6, w - 260)
                title.frame = NSRect(x: 29, y: y + 14, width: titleW, height: 20)
                sessionDoc.addSubview(title)
                let badge = Chip("Em sessão", .badge(.ok))
                badge.setFrameOrigin(NSPoint(x: title.frame.maxX + 6, y: y + 14))
                sessionDoc.addSubview(badge)
                let off = Btn("Desconectar", .danger, .regular, symbol: "power", onClick: { [weak self] in self?.sessionBannerAction() })
                let offW = off.intrinsicContentSize.width
                off.frame = NSRect(x: 16 + w - 13 - offW, y: y + 11, width: offW, height: 30)
                sessionDoc.addSubview(off)
                y += 48
                let summary = clientVideoSummary()
                let summaryH = UI.height(summary, UI.font(13), width: w - 26)
                let summaryLabel = UI.wrapping(summary)
                summaryLabel.frame = NSRect(x: 29, y: y, width: w - 26, height: summaryH)
                sessionDoc.addSubview(summaryLabel)
                y += summaryH + 6
                y += addConnectedLine(to: sessionDoc, x: 29, y: y, width: w - 26) + 13
            } else {
                y += 12 + addStepper(to: sessionDoc, x: 29, y: y + 12, width: w - 26) + 8
            }
            card.frame = NSRect(x: 16, y: top, width: w, height: y - top)
            y += 14
        }

        if hostPanel.isStreaming {
            sessionDoc.addSubview(UI.card(NSRect(x: 16, y: y, width: w, height: 60)))
            let title = UI.label("Este Mac está transmitindo", 13, .semibold)
            title.frame = NSRect(x: 29, y: y + 12, width: w - 180, height: 18)
            sessionDoc.addSubview(title)
            let message = UI.label(hostPanel.statusMessage, 11.5, .regular, Theme.muted.color)
            message.frame = NSRect(x: 29, y: y + 32, width: w - 180, height: 16)
            sessionDoc.addSubview(message)
            let stop = Btn("Interromper", .danger, .small, onClick: { [weak self] in self?.hostPanel.toggleSharing() })
            let stopW = stop.intrinsicContentSize.width
            stop.frame = NSRect(x: 16 + w - 13 - stopW, y: y + 17, width: stopW, height: 26)
            sessionDoc.addSubview(stop)
            y += 74
        }

        if process == nil && !hostPanel.isStreaming {
            y += 26
            sessionDoc.addSubview(UI.icon("play", 30, Theme.muted.color, frame: NSRect(x: (width - 40) / 2, y: y, width: 40, height: 40)))
            y += 50
            let title = UI.label("Nenhuma sessão ativa", 15, .bold)
            title.alignment = .center
            title.frame = NSRect(x: 16, y: y, width: w, height: 20)
            sessionDoc.addSubview(title)
            y += 26
            let text = "Conecte a um computador salvo para ver o player ao vivo, com mouse capturado e telemetria."
            let textW = min(420, w)
            let textH = UI.height(text, UI.font(13), width: textW)
            let hint = UI.wrapping(text, 13, .regular, Theme.muted.color)
            hint.alignment = .center
            hint.frame = NSRect(x: (width - textW) / 2, y: y, width: textW, height: textH)
            sessionDoc.addSubview(hint)
            y += textH + 14
            var buttons: [Btn] = []
            if let last = savedDevices.devices.max(by: { $0.lastConnected < $1.lastConnected }) {
                buttons.append(Btn("Conectar ao \(last.title)", .primary, .large, onClick: { [weak self] in
                    self?.connectSaved(endpoint: last.endpoint)
                }))
            }
            buttons.append(Btn("Ver computadores", .normal, .large, onClick: { [weak self] in self?.showSection(.client) }))
            let widths = buttons.map { min($0.intrinsicContentSize.width, (w - 8) / CGFloat(buttons.count)) }
            var x = (width - widths.reduce(0, +) - 8 * CGFloat(buttons.count - 1)) / 2
            for (button, buttonW) in zip(buttons, widths) {
                button.frame = NSRect(x: x, y: y, width: buttonW, height: 42)
                sessionDoc.addSubview(button)
                x += buttonW + 8
            }
            y += 42 + 30
        }

        let header = UI.sectionHeader("Atalhos durante a sessão")
        header.frame = NSRect(x: 20, y: y, width: w - 8, height: 15)
        sessionDoc.addSubview(header)
        y += 22
        let shortcuts: [(String, String)] = [
            ("Liberar ou capturar o mouse", "Ctrl+Alt+Shift+Z"),
            ("Alternar o modo do mouse", "Ctrl+Alt+Shift+M"),
            ("Tela cheia", "Ctrl+Alt+Shift+X ou F"),
            ("Overlay de estatísticas", "Ctrl+Alt+Shift+O"),
            ("Atalhos do sistema no Host", "Ctrl+Alt+Shift+K"),
            ("Ligar ou desligar o microfone", "Ctrl+Alt+Shift+F8"),
            ("Minimizar o player", "Ctrl+Alt+Shift+D"),
            ("Encerrar a sessão", "Ctrl+Alt+Shift+Q")
        ]
        let card = UI.card(.zero)
        sessionDoc.addSubview(card)
        let top = y
        for (index, item) in shortcuts.enumerated() {
            if index > 0 { sessionDoc.addSubview(UI.line(NSRect(x: 17, y: y, width: w - 2, height: 1))); y += 1 }
            let name = UI.label(item.0)
            name.frame = NSRect(x: 29, y: y + 7, width: w - 220, height: 18)
            sessionDoc.addSubview(name)
            let key = Chip(item.1, .code)
            key.setFrameOrigin(NSPoint(x: 16 + w - 13 - key.frame.width, y: y + 8))
            sessionDoc.addSubview(key)
            y += 32
        }
        card.frame = NSRect(x: 16, y: top, width: w, height: y - top)
        y += 16
        sessionDoc.setFrameSize(NSSize(width: width, height: max(sessionScroll.contentSize.height, y)))
    }

    func connectSaved(endpoint: String) {
        guard process == nil, let device = savedDevices.devices.first(where: { $0.endpoint == endpoint }) else { return }
        ip.stringValue = device.address
        useHostPassword.state = .off
        hostPasswordField.isHidden = true
        showSection(.client)
        connect()
    }

    // MARK: - Configurações

    static let settingsCategories = [("Tela", "display"), ("Vídeo", "film"), ("Áudio", "speaker.wave.2"),
                                     ("Entrada", "computermouse"), ("Extras", "puzzlepiece")]

    func openSettings(scope: Int, category: Int) {
        settingsScope = scope
        settingsCategory = category
        settingsScopeTabs.selectedSegment = scope
        showSection(.settings)
    }

    @objc func openClientSettings() { openSettings(scope: 0, category: 0) }

    private var settingsShape: String {
        "\(profiles.activeID)-\(profiles.activeTitle)-\(settingsScope)-\(settingsCategory)-\(Int(settingsContainer.bounds.width))-\(hostPanel.hasMissingPermissions)-"
            + "\(selectedResolutionOption().isCustom)-\(shortcutAccessButton.isHidden)-\(openDetails.sorted())-\(copiedKey ?? "")"
    }

    // Só remonta quando a forma muda, para não interromper um arraste de controle.
    func layoutSettingsPageIfNeeded() {
        if settingsSignature != settingsShape { layoutSettingsPage() }
    }

    func layoutSettingsPage() {
        guard uiBuilt else { return }
        settingsSignature = settingsShape
        let size = settingsContainer.bounds.size
        let rail: CGFloat = 176
        settingsRail.frame = NSRect(x: 16, y: 16, width: rail, height: max(0, size.height - 32))
        settingsRail.subviews.forEach { $0.removeFromSuperview() }
        settingsScopeTabs.frame = NSRect(x: 0, y: 0, width: rail, height: 30)
        settingsRail.addSubview(settingsScopeTabs)
        let categories = settingsScope == 0 ? Self.settingsCategories : [("Host", "shield")]
        for (index, category) in categories.enumerated() {
            let button = Btn(category.0, .category, .regular, symbol: category.1, onClick: { [weak self] in
                guard let self else { return }
                self.settingsCategory = index
                self.layoutSettingsPage()
                self.settingsScroll.documentView?.scroll(.zero)
            })
            button.selected = index == settingsCategory
            button.frame = NSRect(x: 0, y: 40 + CGFloat(index) * 32, width: rail, height: 30)
            settingsRail.addSubview(button)
        }

        settingsScroll.frame = NSRect(x: 16 + rail, y: 0, width: size.width - rail - 16, height: size.height)
        hostPanel.setSettingsVisible(section == .settings && settingsScope == 1)
        let doc = settingsScope == 0 ? clientSettingsDoc : hostSettingsDoc
        if settingsScroll.documentView !== doc { settingsScroll.documentView = doc }
        doc.subviews.forEach { $0.removeFromSuperview() }
        let width = settingsScroll.contentSize.width
        let groupW = min(720, width - 32)
        var y: CGFloat = 16
        y += addPermissionAlert(to: doc, x: 16, y: y, width: groupW)

        if settingsScope == 0 {
            y += SettingsGroup.add([profileRow()], to: doc, x: 16, y: y, width: groupW) + 12
            y += SettingsGroup.add(settingRows(settingsCategory), to: doc, x: 16, y: y, width: groupW)
        } else {
            let view = hostPanel.makeSettingsView()
            hostPanel.layoutSettings(width: groupW)
            view.setFrameOrigin(NSPoint(x: 16, y: y))
            doc.addSubview(view)
            y += view.frame.height
        }
        let note = "As alterações são salvas automaticamente e aplicadas enquanto nenhuma sessão estiver ativa."
        let noteH = UI.height(note, UI.font(11.5), width: groupW)
        let label = UI.wrapping(note, 11.5, .regular, Theme.muted.color)
        label.frame = NSRect(x: 16, y: y + 10, width: groupW, height: noteH)
        doc.addSubview(label)
        y += noteH + 26
        doc.setFrameSize(NSSize(width: width, height: max(settingsScroll.contentSize.height, y)))
    }

    // O perfil em uso fica no topo de todas as categorias: é nele que as mudanças abaixo são salvas.
    private func profileRow() -> SettingRow {
        profilePopup.removeAllItems()
        for (title, symbol) in ReadyProfile.all.map({ ($0.title, $0.symbol) }) + profiles.custom.map({ ($0.name, "slider.horizontal.3") }) {
            // Direto no menu: addItem(withTitle:) apagaria outro item com o mesmo nome.
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            item.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
            profilePopup.menu?.addItem(item)
        }
        let ids = ReadyProfile.all.map(\.id) + profiles.custom.map(\.id)
        profilePopup.selectItem(at: ids.firstIndex(of: profiles.activeID) ?? 0)
        profilePopup.setAccessibilityLabel("Perfil")
        let hint = profiles.ready == nil ? "O que você mudar aqui fica salvo neste perfil."
            : "Perfil pronto: os ajustes dele ficam travados. Crie um perfil para mudar tudo."
        let create = Btn("Criar perfil", .normal, .small, symbol: "plus", target: self, action: #selector(createProfile))
        create.isEnabled = profiles.custom.count < ProfileStore.maxProfiles
        let popup = profilePopup, createW = create.intrinsicContentSize.width
        return SettingRow("Perfil", hint, size: NSSize(width: 190 + 8 + createW, height: 28), views: [popup, create]) { area in
            popup.frame = NSRect(x: area.minX, y: area.minY, width: 190, height: 28)
            create.frame = NSRect(x: popup.frame.maxX + 8, y: area.minY + 1, width: createW, height: 26)
        }
    }

    // Dica do ajuste, ou o aviso de que o perfil pronto não deixa mexer nele.
    private func hint(_ key: String, _ text: String? = nil) -> String? {
        profiles.isFixed(key) ? "Fixo no perfil \(profiles.activeTitle)." : text
    }

    private func switchRow(_ title: String, _ control: NSButton, hint: String? = nil) -> SettingRow {
        control.setAccessibilityLabel(title)
        return SettingRow(title, hint, control: control, size: Switch.size)
    }

    private func segmentRow(_ title: String, _ control: Segmented, hint: NSTextField, lines: Int) -> SettingRow {
        var row = SettingRow(title, nil, control: control, size: NSSize(width: min(400, control.idealWidth), height: 30))
        row.hintView = hint
        row.hintLines = lines
        return row
    }

    private func popupRow(_ title: String, _ popup: NSPopUpButton, hint: String? = nil) -> SettingRow {
        SettingRow(title, hint, control: popup, size: NSSize(width: 270, height: 28))
    }

    private func sliderRow(_ title: String, hint: String?, hintView: NSTextField?, slider: NSSlider,
                           field: NSTextField, unit: String, reset: Btn) -> SettingRow {
        let unitLabel = UI.label(unit, 11, .regular, Theme.muted.color)
        slider.setAccessibilityLabel(title)
        field.setAccessibilityLabel("\(title): valor exato")
        reset.setAccessibilityLabel("Voltar \(title) ao padrão")
        var row = SettingRow(title, hint, size: NSSize(width: 360, height: 28), views: [slider, field, unitLabel, reset]) { area in
            let resetW = reset.intrinsicContentSize.width
            reset.frame = NSRect(x: area.maxX - resetW, y: area.minY + 1, width: resetW, height: 26)
            unitLabel.frame = NSRect(x: reset.frame.minX - 40, y: area.minY + 6, width: 36, height: 16)
            field.frame = NSRect(x: unitLabel.frame.minX - 58, y: area.minY, width: 56, height: 28)
            slider.frame = NSRect(x: area.minX, y: area.minY + 3, width: field.frame.minX - area.minX - 8, height: 22)
        }
        row.hintView = hintView
        return row
    }

    private func settingRows(_ category: Int) -> [SettingRow] {
        switch category {
        case 0:
            var rows = [segmentRow("Onde transmitir", displayTargetControl, hint: displayTargetHint, lines: 2)]
            if displayTargetControl.selectedSegment == 2 {
                rows.append(switchRow("Apagar as outras telas", onlyVirtualOption,
                                      hint: "Só o monitor virtual fica ligado no Host. As telas voltam ao sair."))
            }
            rows.append(popupRow("Resolução", resolutionPopup))
            if selectedResolutionOption().isCustom {
                let by = UI.label("×", 13, .semibold, Theme.muted.color)
                updateCustomAspectLabel()
                let width = customWidthField, height = customHeightField, aspect = customAspectLabel
                width.setAccessibilityLabel("Largura")
                height.setAccessibilityLabel("Altura")
                rows.append(SettingRow("Tamanho personalizado", nil, size: NSSize(width: 340, height: 28),
                                       views: [width, by, height, aspect]) { area in
                    width.frame = NSRect(x: area.minX, y: area.minY, width: 80, height: 28)
                    by.frame = NSRect(x: width.frame.maxX + 4, y: area.minY + 5, width: 14, height: 18)
                    height.frame = NSRect(x: by.frame.maxX + 4, y: area.minY, width: 80, height: 28)
                    aspect.frame = NSRect(x: height.frame.maxX + 8, y: area.minY + 6, width: area.maxX - height.frame.maxX - 8, height: 16)
                })
            }
            rows.append(sliderRow("Escala da resolução", hint: nil, hintView: scaleValueLabel, slider: scaleSlider,
                                  field: scaleNumberField, unit: "%", reset: scaleResetButton))
            rows.append(SettingRow("Janela", nil, control: windowModeControl,
                                   size: NSSize(width: windowModeControl.idealWidth, height: 30)))
            return rows
        case 1:
            return [
                sliderRow("Taxa de quadros (FPS)", hint: "Quadros por segundo pedidos ao Host.", hintView: nil,
                          slider: fpsSlider, field: customFpsField, unit: "fps", reset: fpsResetButton),
                switchRow("Bitrate automático", autoBitrateOption, hint: "Calculado pela resolução e pelo FPS."),
                sliderRow("Bitrate", hint: nil, hintView: bitrateValueLabel, slider: bitrateSlider,
                          field: bitrateNumberField, unit: "Mbps", reset: bitrateResetButton),
                switchRow("Taxa fixa", fixedRateOption, hint: "Não reduz quando a internet piora. O vídeo pode travar."),
                segmentRow("Prioridade", sessionModeControl, hint: sessionModeHint, lines: 1),
                popupRow("Codec", codecPopup, hint: hint("client.codec")),
                switchRow("Texto nítido (YUV 4:4:4)", yuv444Option,
                          hint: hint("client.yuv444", "Letras coloridas sem borrão. Precisa do codec Automático ou HEVC.")),
                switchRow("10 bits", hdrOption),
                switchRow("V-Sync (evita tearing)", vsyncOption, hint: hint("client.vsync")),
                switchRow("Suavização de quadros (Frame Pacing)", framePacingOption),
                switchRow("Overlay de estatísticas", overlayOption, hint: "Ctrl+Alt+Shift+O durante a sessão.")
            ]
        case 2:
            return [
                switchRow("Ouvir som do computador", audioOption),
                switchRow("Tocar só neste Mac", muteHostOption,
                          hint: "O Host fica sem som durante a sessão. O som volta ao sair."),
                popupRow("Canais", audioChannelsPopup),
                switchRow("Enviar microfone", micOption, hint: "Ctrl+Alt+Shift+F8 silencia durante a sessão.")
            ]
        case 3:
            var rows = [
                segmentRow("Modo do mouse", mouseModeControl, hint: mouseModeHint, lines: 2),
                switchRow("Mouse sem aceleração do macOS", rawMouseOption,
                          hint: "Vale só enquanto um jogo controla o mouse."),
                segmentRow("Atalhos do sistema no Host", shortcutCaptureControl, hint: shortcutCaptureHint, lines: 2),
                switchRow("Command funciona como Control", commandAsControlOption,
                          hint: "Envia Command como Control, e Control como a tecla Windows."),
                switchRow("Atalhos de texto do Mac", macShortcutsOption,
                          hint: "Command e Option com as setas, apagar palavra e Command+Tab funcionam como no Mac.")
            ]
            if !shortcutAccessButton.isHidden {
                rows.append(SettingRow("Acessibilidade deste Mac", "Libere para capturar mais atalhos.",
                                       control: shortcutAccessButton,
                                       size: NSSize(width: shortcutAccessButton.intrinsicContentSize.width, height: 26)))
            }
            rows.append(switchRow("Controles Xbox (até 4)", gamepadsOption))
            rows.append(switchRow("Vibração", rumbleOption))
            return rows
        default:
            let logs = Btn("Abrir pasta de logs", .normal, .small, symbol: "folder",
                           target: diagnostics, action: #selector(Diagnostics.openLogsFolder))
            logs.toolTip = diagnostics.logsButton.toolTip
            let diagnose = Btn("Logs & Diagnóstico", .normal, .small, symbol: "terminal",
                               onClick: { [weak self] in self?.showSection(.logs) })
            func buttonRow(_ title: String, _ hint: String?, _ button: NSButton) -> SettingRow {
                SettingRow(title, hint, control: button,
                           size: NSSize(width: ceil(button.fittingSize.width), height: 28))
            }
            return [
                switchRow("Clipboard (texto, imagens, arquivos)", clipboardOption),
                popupRow("Modo da webcam", webcamPopup),
                switchRow("Modo Debug (logs detalhados de sessão)", debugLogsOption),
                buttonRow("Diagnóstico", "Relatório local de 20 cenários.", diagnose),
                buttonRow("Pasta de logs", nil, logs),
                buttonRow("Benchmark visual", "Compara este Mac com os outros medidos.", benchmarkButton),
                buttonRow("Último erro", "Copia o texto do erro mais recente.", copyLastErrorButton)
            ]
        }
    }

    // MARK: - Logs

    func layoutLogsPage() {
        guard let logs = logsPage else { return }
        let size = logsScroll.contentSize
        logs.debugEnabled = debugLogsOption.state == .on
        logs.header.subviews.forEach { $0.removeFromSuperview() }
        let used = addPermissionAlert(to: logs.header, x: 16, y: 0, width: size.width - 32)
        logs.header.frame = NSRect(x: 0, y: 16, width: size.width, height: used)
        logs.layout(width: size.width, height: size.height)
    }

    // MARK: - Busca global

    func installShortcuts() {
        if let edit = NSApp.mainMenu?.items.last?.submenu {
            let item = NSMenuItem(title: "Buscar…", action: #selector(openPalette), keyEquivalent: "k")
            item.target = self
            edit.addItem(.separator())
            edit.addItem(item)
        }
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, event.window === self.window, self.window.attachedSheet == nil, self.palette == nil,
                  event.charactersIgnoringModifiers == "/",
                  event.modifierFlags.intersection([.command, .control, .option]).isEmpty,
                  !(self.window.firstResponder is NSTextView) else { return event }
            self.openPalette()
            return nil
        }
    }

    @objc func openPalette() {
        guard palette == nil, window.attachedSheet == nil, let root = window.contentView else {
            if let palette { window.makeFirstResponder(palette.query) }
            return
        }
        let view = CommandPalette(items: paletteItems(), frame: root.bounds)
        view.onClose = { [weak self] in self?.closePalette() }
        root.addSubview(view)
        palette = view
        window.makeFirstResponder(view.query)
    }

    func closePalette() {
        palette?.removeFromSuperview()
        palette = nil
        window.makeFirstResponder(nil)
    }

    func paletteItems() -> [PaletteItem] {
        var items: [PaletteItem] = []
        for device in savedDevices.devices {
            items.append(PaletteItem(group: "Computadores", title: device.title, symbol: "desktopcomputer",
                                     subtitle: "Conectar · " + networkName(device.address),
                                     keywords: "conectar computador \(device.address)",
                                     run: { [weak self] in self?.connectSaved(endpoint: device.endpoint) }))
        }
        for host in unseenDiscoveredHosts() {
            items.append(PaletteItem(group: "Computadores", title: discoveredNames[host] ?? host, symbol: "wifi",
                                     subtitle: "Parear com PIN · " + networkName(host),
                                     keywords: "encontrado rede parear pin \(host)",
                                     run: { [weak self] in
                guard let self, self.process == nil, !self.awaitingPermission else { return }
                self.ip.stringValue = host
                self.useHostPassword.state = .off
                self.showSection(.client)
                self.connect()
            }))
        }
        for device in hostPanel.pairedDevices {
            items.append(PaletteItem(group: "Aparelhos pareados", title: device.name, symbol: "iphone",
                                     subtitle: "Este Mac", keywords: "aparelho dispositivo pareado revogar renomear permissões",
                                     run: { [weak self] in
                self?.showSection(.host)
                self?.hostPanel.revealDevice(device.id)
            }))
        }
        let settings: [(Int, String, String)] = [
            (0, "Onde transmitir", "monitor virtual tela"), (0, "Resolução", "1080p 1440p 4k ultrawide personalizada"),
            (0, "Escala da resolução", "zoom"), (0, "Janela", "tela cheia"),
            (1, "Taxa de quadros (FPS)", "fps frame rate"), (1, "Bitrate", "mbps banda automático"),
            (1, "Codec", "h264 hevc h265 av1"), (1, "Texto nítido (YUV 4:4:4)", "444 cor"), (1, "10 bits", "hdr cor"),
            (1, "V-Sync", "tearing"), (1, "Frame Pacing", "suavização"), (1, "Overlay de estatísticas", "hud telemetria"),
            (2, "Som do computador", "áudio canais surround"), (2, "Microfone", "mic voz"),
            (3, "Modo do mouse", "automático absoluto relativo desktop jogo ponteiro velocidade"), (3, "Atalhos do sistema", "teclado"), (3, "Controles Xbox", "gamepad vibração"),
            (4, "Clipboard", "área de transferência"), (4, "Webcam", "câmera"), (4, "Modo Debug", "logs depuração"),
            (4, "Benchmark visual", "desempenho")
        ]
        for (category, title, words) in settings {
            items.append(PaletteItem(group: "Ajustes", title: title, symbol: "gearshape",
                                     subtitle: "Cliente · " + Self.settingsCategories[category].0, keywords: words,
                                     run: { [weak self] in self?.openSettings(scope: 0, category: category) }))
        }
        for title in ["Monitor Virtual do Host", "Limite de bitrate", "Áudio do sistema", "Receber conexões ao abrir",
                      "Permissão padrão ao parear", "Escopo e aplicativos oferecidos"] {
            items.append(PaletteItem(group: "Ajustes", title: title, symbol: "gearshape", subtitle: "Host",
                                     keywords: "host este mac", run: { [weak self] in self?.openSettings(scope: 1, category: 0) }))
        }
        let status = hostPanel.permissionStatus
        items.append(PaletteItem(group: "Permissões", title: "Configurar permissões deste Mac", symbol: "lock.shield",
                                 keywords: "assistente controle tela", run: { [weak self] in self?.openPermissionSettings() }))
        items.append(PaletteItem(group: "Permissões", title: "Gravação de Tela", symbol: "rectangle.dashed.badge.record",
                                 subtitle: status.capture ? "Autorizada" : "Pendente", keywords: "permissão captura cap0",
                                 run: { [weak self] in self?.hostPanel.openScreenCaptureSettings() }))
        items.append(PaletteItem(group: "Permissões", title: "Acessibilidade", symbol: "accessibility",
                                 subtitle: status.input ? "Autorizada" : "Pendente", keywords: "permissão controle mouse teclado acc0",
                                 run: { [weak self] in self?.hostPanel.openAccessibilitySettings() }))
        items.append(PaletteItem(group: "Permissões", title: "Rede Local", symbol: "network",
                                 subtitle: "Abrir Ajustes", keywords: "permissão rede",
                                 run: { [weak self] in self?.openLocalNetworkSettings() }))
        func action(_ title: String, _ symbol: String, _ words: String, _ run: @escaping () -> Void) {
            items.append(PaletteItem(group: "Ações", title: title, symbol: symbol, keywords: words, run: run))
        }
        action(hostPanel.isSharing ? "Pausar Host" : "Retomar Host", hostPanel.isSharing ? "pause" : "play",
               "receber conexões") { [weak self] in self?.hostPanel.toggleSharing() }
        action("Atualizar lista de computadores", "arrow.clockwise", "procurar rede") { [weak self] in
            self?.showSection(.client)
            self?.scan(fresh: true)
        }
        if process != nil {
            action("Desconectar", "power", "encerrar cancelar sessão") { [weak self] in self?.connect() }
        }
        action("Conectar por IP", "globe", "endereço manual") { [weak self] in
            guard let self else { return }
            self.showSection(.client)
            self.window.makeFirstResponder(self.ip)
        }
        for (id, name, symbol) in ReadyProfile.all.map({ ($0.id, $0.title, $0.symbol) })
            + profiles.custom.map({ ($0.id, $0.name, "slider.horizontal.3") }) {
            items.append(PaletteItem(group: "Perfis", title: "Perfil \(name)", symbol: symbol,
                                     subtitle: id == profiles.activeID ? "Em uso" : "", keywords: "perfil rápido trocar usar",
                                     run: { [weak self] in self?.chooseProfile(id) }))
        }
        if profiles.custom.count < ProfileStore.maxProfiles {
            action("Criar perfil", "plus", "perfil rápido personalizado novo") { [weak self] in self?.createProfile() }
        }
        action("Alternar tema", "circle.lefthalf.filled", "claro escuro") { [weak self] in self?.toggleTheme() }
        action("Abrir pasta de logs", "folder", "arquivos") { [weak self] in self?.diagnostics.openLogsFolder() }
        action("Rodar diagnóstico", "chart.line.uptrend.xyaxis", "rede teste") { [weak self] in
            self?.showSection(.logs)
            self?.diagnostics.start()
        }
        if !lastErrorSummary.isEmpty || !lastErrorLine.isEmpty {
            action("Copiar último erro", "doc.on.doc", "relatório") { [weak self] in self?.copyLastError() }
        }
        for target in AppSection.allCases {
            items.append(PaletteItem(group: "Abas", title: target.title, symbol: target.symbol, keywords: "ir abrir",
                                     run: { [weak self] in self?.showSection(target) }))
        }
        return items
    }

    // MARK: - PIN

    func syncPinSheet() {
        if comparison.isHidden { dismissedPin = "" }
        let code = comparison.stringValue
        let wanted = !comparison.isHidden && code != dismissedPin && (window.isVisible || window.isMiniaturized)
        if let sheet = pinSheet, !wanted || pinSheetCode != code {
            window.endSheet(sheet)
            pinSheet = nil
        }
        guard wanted, pinSheet == nil else { return }
        if palette != nil { closePalette() }
        let size = NSSize(width: 380, height: 212)
        let sheet = NSPanel(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        let content = Surface(frame: NSRect(origin: .zero, size: size), fill: Theme.panel.color)
        let title = UI.label("Parear com \(connectionName())", 15, .bold)
        title.alignment = .center
        title.frame = NSRect(x: 16, y: 18, width: size.width - 32, height: 20)
        content.addSubview(title)
        let hint = UI.label("Digite este PIN no aplicativo do Host para parear.", 12, .regular, Theme.muted.color)
        hint.alignment = .center
        hint.frame = NSRect(x: 16, y: 44, width: size.width - 32, height: 16)
        content.addSubview(hint)
        let digits = code.split(separator: " ").map(String.init)
        var x = (size.width - CGFloat(digits.count) * 49 + 7) / 2
        for digit in digits {
            content.addSubview(Surface(frame: NSRect(x: x, y: 74, width: 42, height: 52), fill: Theme.field.color,
                                       border: Theme.line.color, radius: Theme.radiusSmall))
            let label = UI.label(digit, 24, .semibold)
            label.font = UI.mono(24, .semibold)
            label.alignment = .center
            label.frame = NSRect(x: x, y: 85, width: 42, height: 30)
            content.addSubview(label)
            x += 49
        }
        let cancel = Btn("Cancelar", .normal, .regular, onClick: { [weak self] in
            guard let self else { return }
            self.dismissedPin = code
            self.syncPinSheet()
            self.sessionBannerAction()
        })
        cancel.keyEquivalent = "\u{1b}"
        let copy = copyPinButton()
        let total = cancel.intrinsicContentSize.width + copy.intrinsicContentSize.width + 8
        cancel.frame = NSRect(x: (size.width - total) / 2, y: 156, width: cancel.intrinsicContentSize.width, height: 30)
        copy.frame = NSRect(x: cancel.frame.maxX + 8, y: 156, width: copy.intrinsicContentSize.width, height: 30)
        content.addSubview(cancel)
        content.addSubview(copy)
        content.setAccessibilityLabel("PIN de pareamento \(code)")
        sheet.contentView = content
        pinSheet = sheet
        pinSheetCode = code
        window.beginSheet(sheet)
    }
}
