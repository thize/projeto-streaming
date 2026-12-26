import XCTest

final class SessionTests: XCTestCase {
    private func appFrameIsLandscape(_ app:XCUIApplication) -> Bool { app.frame.width > app.frame.height }
    func testCatalog() {
        let app = XCUIApplication()
        continueAfterFailure = false
        app.launchEnvironment = ["STREAM_UI_CATALOG":"1"]
        app.launchArguments = ["-AppleLanguages","(pt-BR)","-AppleLocale","pt_BR"]
        app.launch()
        defer { app.terminate() }
        let launch = app.buttons["catalog.open.0"]
        let close = app.buttons["catalog.close.0"]
        let other = app.buttons["catalog.open.1"]
        XCTAssertTrue(launch.waitForExistence(timeout:15))
        XCTAssertFalse(close.exists)
        XCTAssertFalse(app.buttons["catalog.close.1"].exists)
        XCTAssertEqual(other.label,"Retomar")
        other.tap()
        XCTAssertTrue(app.staticTexts["O Mac recusou o pedido para Editor.app."].waitForExistence(timeout:6))
        launch.tap()
        XCTAssertTrue(close.waitForExistence(timeout:6))
        XCTAssertEqual(launch.label,"Retomar")
        XCTAssertFalse(app.buttons["catalog.close.1"].exists)
        let image = XCTAttachment(screenshot:XCUIScreen.main.screenshot())
        image.name = "biblioteca"
        image.lifetime = .keepAlways
        add(image)
        close.tap()
        app.alerts.buttons["Cancelar"].tap()
        XCTAssertTrue(close.exists)
        close.tap()
        app.alerts.buttons["Pedir encerramento"].tap()
        XCTAssertTrue(app.staticTexts["Trilha.app foi encerrado."].waitForExistence(timeout:6))
        XCTAssertFalse(close.exists)
        XCTAssertEqual(launch.label,"Abrir")
    }
    func testLiveCatalog() throws {
        guard let token = ProcessInfo.processInfo.environment["STREAM_CATALOG_LOOPBACK"] else {
            throw XCTSkip("Run mobile/ios/session-ui.py with --catalog")
        }
        continueAfterFailure = false
        let app = XCUIApplication()
        let service = "local.stream.test." + UUID().uuidString
        app.launchArguments = ["-hosts","(\"127.0.0.1\")","-mute","YES","-AppleLanguages","(pt-BR)","-AppleLocale","pt_BR"]
        app.launchEnvironment = ["STREAM_TEST_PAIR":service, "STREAM_TEST_SEED":token, "STREAM_TEST_START_HOME":"1"]
        defer {
            app.terminate()
            app.launchEnvironment = ["STREAM_TEST_CLEAN": service]
            app.launch()
            app.terminate()
        }
        app.launch()
        let denied = ProcessInfo.processInfo.environment["STREAM_CATALOG_DENIED"] == "1"
        let browse = app.buttons["Aplicativos"]
        let launch = app.buttons["catalog.open.0"]
        let close = app.buttons["catalog.close.0"]
        let protected = app.buttons["catalog.close.1"]
        let leave = app.buttons["Sair"]
        func connectWithLibrary() {
            let settings = app.buttons["Ajustes"]
            XCTAssertTrue(settings.waitForExistence(timeout:10))
            settings.tap()
            let toggle = app.switches["session.library"].firstMatch
            XCTAssertTrue(toggle.waitForExistence(timeout:8))
            if !toggle.isHittable { app.swipeUp() }
            XCTAssertEqual(toggle.value as? String, "0")
            toggle.coordinate(withNormalizedOffset:CGVector(dx:0.92,dy:0.5)).tap()
            XCTAssertEqual(toggle.value as? String, "1")
            app.buttons["OK"].tap()
            let connect = app.buttons["Conectar"]
            XCTAssertTrue(connect.waitForExistence(timeout:8))
            connect.tap()
            let approve = app.buttons["Confirmar e conectar"]
            XCTAssertTrue(approve.waitForExistence(timeout:5))
            XCTAssertEqual(app.staticTexts["review.ip"].label,"127.0.0.1")
            XCTAssertTrue(app.staticTexts["Biblioteca"].exists)
            approve.tap()
            if denied {
                let notice = app.staticTexts["catalog.notice"]
                XCTAssertTrue(notice.waitForExistence(timeout:15))
                XCTAssertTrue(notice.label.contains("indisponível"))
                XCTAssertFalse(browse.exists)
                XCTAssertTrue(leave.waitForExistence(timeout:5))
                leave.tap()
                XCTAssertTrue(app.buttons["Conectar"].waitForExistence(timeout:8))
                return
            }
            XCTAssertTrue(browse.waitForExistence(timeout:18))
            browse.tap()
            XCTAssertTrue(launch.waitForExistence(timeout:8))
            XCTAssertFalse(protected.exists)
        }
        connectWithLibrary()
        if denied { return }
        XCTAssertFalse(close.exists)
        XCTAssertEqual(launch.label,"Abrir")
        let other = app.buttons["catalog.open.1"]
        XCTAssertEqual(other.label,"Retomar")
        other.tap()
        XCTAssertTrue(app.staticTexts["O Mac recusou o pedido para Puzzle.app."].waitForExistence(timeout:6))
        launch.tap()
        XCTAssertTrue(close.waitForExistence(timeout:6))
        XCTAssertFalse(protected.exists)
        close.tap()
        app.alerts.buttons["Cancelar"].tap()
        XCTAssertTrue(close.exists)
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for:.runningBackground,timeout:5) || app.state == .runningBackgroundSuspended)
        app.activate()
        let resume = app.buttons["Reconectar"]
        XCTAssertTrue(resume.waitForExistence(timeout:10))
        XCTAssertFalse(close.exists)
        resume.tap()
        XCTAssertTrue(leave.waitForExistence(timeout:15))
        XCTAssertFalse(browse.waitForExistence(timeout:2))
        XCTAssertFalse(app.staticTexts["catalog.notice"].exists)
        leave.tap()
        connectWithLibrary()
        XCTAssertEqual(launch.label,"Retomar")
        XCTAssertTrue(close.exists)
        launch.tap()
        XCTAssertTrue(app.staticTexts["Demo.app voltou ao primeiro plano."].waitForExistence(timeout:6))
        close.tap()
        app.alerts.buttons["Pedir encerramento"].tap()
        XCTAssertTrue(app.staticTexts["Demo.app foi encerrado."].waitForExistence(timeout:6))
        XCTAssertFalse(close.exists)
        XCTAssertFalse(protected.exists)
        XCTAssertEqual(launch.label,"Abrir")
        app.buttons["Voltar"].tap()
        leave.tap()
        XCTAssertTrue(app.buttons["Conectar"].waitForExistence(timeout:8))
    }

    func testSavedReconnect() throws {
        guard let token = ProcessInfo.processInfo.environment["STREAM_LOOPBACK"] else {
            throw XCTSkip("Run mobile/ios/session-ui.py with --resume")
        }
        continueAfterFailure = false
        let app = XCUIApplication()
        let service = "local.stream.test." + UUID().uuidString
        app.launchArguments = ["-hosts","(\"127.0.0.1\")","-mute","YES","-AppleLanguages","(pt-BR)"]
        defer {
            app.terminate()
            app.launchEnvironment = ["STREAM_TEST_CLEAN": service]
            app.launch()
            app.terminate()
        }
        let connected = app.buttons["Sair"]
        let resume = app.buttons["Reconectar"]
        func background() {
            XCTAssertTrue(connected.waitForExistence(timeout:15))
            XCUIDevice.shared.press(.home)
            XCTAssertTrue(app.wait(for:.runningBackground,timeout:4) || app.state == .runningBackgroundSuspended)
            app.activate()
        }
        app.launchEnvironment = ["STREAM_TEST_PAIR":service,"STREAM_TEST_SEED":token]
        app.launch()
        background()
        XCTAssertTrue(resume.waitForExistence(timeout:8))
        resume.tap()
        XCTAssertTrue(connected.waitForExistence(timeout:15))
        connected.tap()
        XCTAssertTrue(app.buttons["Conectar"].waitForExistence(timeout:8))
        XCTAssertFalse(resume.exists)
        app.buttons["Conectar"].tap()
        background()
        let dismiss = app.buttons["Dispensar retomada"]
        XCTAssertTrue(dismiss.waitForExistence(timeout:8))
        dismiss.tap()
        XCTAssertTrue(app.buttons["Conectar"].waitForExistence(timeout:8))
        XCTAssertFalse(resume.exists)
        // Even with a saved credential for this address, an invitation is temporary.
        app.terminate()
        app.launchEnvironment = ["STREAM_TEST_CLEAN":service,"STREAM_TEST_PAIR":service,
                                 "STREAM_TEST_SEED":token,"STREAM_TEST_TOKEN":token]
        app.launch()
        background()
        XCTAssertTrue(app.buttons["Conectar"].waitForExistence(timeout:8))
        XCTAssertFalse(resume.exists)
    }
    func testTextExchange() throws {
        guard let invitation = ProcessInfo.processInfo.environment["STREAM_TEXT_LOOPBACK"] else {
            throw XCTSkip("Start with session-ui.py --text or --text-denied")
        }
        continueAfterFailure = false
        let app = XCUIApplication()
        defer { app.terminate() }
        app.launchEnvironment = ["STREAM_TEST_TOKEN":invitation, "STREAM_TEST_TEXT":"1", "STREAM_AUDIO_PROBE":"1"]
        app.launchArguments = ["-AppleLanguages","(pt-BR)","-AppleLocale","pt_BR"]
        app.launch()
        let controls = app.buttons["Controles"]
        XCTAssertTrue(controls.waitForExistence(timeout:25))
        let open = app.buttons["Trocar texto"]
        if ProcessInfo.processInfo.environment["STREAM_TEXT_DENIED"] == "1" {
            XCTAssertTrue(app.staticTexts["Texto recusado pelo computador"].waitForExistence(timeout:5))
            XCTAssertFalse(open.exists)
        } else {
            XCTAssertTrue(open.waitForExistence(timeout:5))
            open.tap()
            let field = app.textViews["text.draft"]
            XCTAssertTrue(field.waitForExistence(timeout:5))
            let send = app.buttons["text.send"]
            XCTAssertFalse(send.isEnabled)
            field.tap()
            field.typeText("ping")
            XCTAssertTrue(send.isEnabled)
            send.tap()
            XCTAssertTrue(open.waitForExistence(timeout:6))
            open.tap()
            let preview = app.staticTexts["text.preview"]
            XCTAssertTrue(preview.waitForExistence(timeout:8))
            XCTAssertEqual(preview.label, "Resposta do Mac")
            XCTAssertTrue(app.buttons["text.copy"].exists)
            app.buttons["text.discard"].tap()
            XCTAssertFalse(preview.exists)
            app.buttons["text.disable"].tap()
            app.buttons["Desativar"].tap()
            XCTAssertTrue(controls.waitForExistence(timeout:6))
            XCTAssertFalse(open.exists)
        }
        app.buttons["Sair"].tap()
        XCTAssertTrue(app.buttons["Adicionar por IP"].waitForExistence(timeout:8))
    }
    func testDirectTouch() throws {
        guard let invitation = ProcessInfo.processInfo.environment["STREAM_LOOPBACK"] else {
            throw XCTSkip("Start with mobile/ios/session-ui.py and a simulator UDID")
        }
        continueAfterFailure = false
        let app = XCUIApplication()
        defer { app.terminate(); XCUIDevice.shared.orientation = .portrait }
        XCUIDevice.shared.orientation = .portrait
        app.launchEnvironment = ["STREAM_TEST_PAD":"1", "STREAM_TEST_TOKEN":invitation]
        app.launchArguments = ["-relative","NO","-hosts","()","-AppleLanguages","(pt-BR)","-AppleLocale","pt_BR"]
        app.launch()
        let surface = app.descendants(matching:.any)["session.direct"].firstMatch
        XCTAssertTrue(surface.waitForExistence(timeout:20))
        let ready = NSPredicate(format:"exists == false")
        wait(for:[expectation(for:ready,evaluatedWith:app.staticTexts["Aguardando vídeo…"])],timeout:10)
        let center = surface.coordinate(withNormalizedOffset:CGVector(dx:0.5,dy:0.5))
        let border = surface.coordinate(withNormalizedOffset:CGVector(dx:0.5,dy:0.12))
        center.tap()
        XCTAssertEqual(surface.value as? String, "10")
        border.press(forDuration:0.2,thenDragTo:center)
        XCTAssertEqual(surface.value as? String, "10")
        center.press(forDuration:0.2,thenDragTo:border)
        XCTAssertEqual(surface.value as? String, "1010")
        center.tap()
        XCTAssertEqual(surface.value as? String, "101010")
        app.buttons["Sair"].tap()
        XCTAssertTrue(app.buttons["Adicionar por IP"].waitForExistence(timeout:8))
    }

    func testTwoFingerScroll() throws {
        let env = ProcessInfo.processInfo.environment
        guard let invitation = env["STREAM_LOOPBACK"] else {
            throw XCTSkip("Start with session-ui.py --scroll")
        }
        let direct = env["STREAM_SCROLL_DIRECT"] == "1"
        continueAfterFailure = false
        let app = XCUIApplication()
        defer { app.terminate() }
        XCUIDevice.shared.orientation = .portrait
        app.launchEnvironment = ["STREAM_TEST_PAD":"1", "STREAM_TEST_TOKEN":invitation]
        app.launchArguments = ["-relative",direct ? "NO" : "YES","-hosts","()","-AppleLanguages","(pt-BR)","-AppleLocale","pt_BR"]
        app.launch()
        let pad = app.descendants(matching:.any)[direct ? "session.direct" : "session.touchpad"].firstMatch
        XCTAssertTrue(pad.waitForExistence(timeout:20))
        let ready = NSPredicate(format:"exists == false")
        wait(for:[expectation(for:ready,evaluatedWith:app.staticTexts["Aguardando vídeo…"])],timeout:10)
        let area = pad.frame
        let middle = CGPoint(x:area.midX,y:area.midY)
        func seen() -> String { (pad.value as? String ?? "").replacingOccurrences(of:",",with:"") }
        // The pointer goes under the fingers in direct touch, and no button is pressed in either mode.
        let here = direct ? "0" : ""
        StreamTwoFingerDrag(middle,CGPoint(x:middle.x,y:middle.y-150),0.5,0.3)
        XCTAssertEqual(seen(),here+"d")
        StreamTwoFingerDrag(middle,CGPoint(x:middle.x,y:middle.y+150),0.5,0.3)
        XCTAssertEqual(seen(),here+"d"+here+"u")
        StreamTwoFingerDrag(middle,CGPoint(x:middle.x-110,y:middle.y+4),0.5,0.3)
        XCTAssertEqual(seen(),here+"d"+here+"u"+here+"r")
        pad.twoFingerTap()
        XCTAssertTrue(seen().hasSuffix("r20"),seen())
        // A flick goes on by itself. The next tap only stops it, and the one after it clicks.
        StreamTwoFingerDrag(middle,CGPoint(x:middle.x,y:middle.y-200),0.12,0)
        pad.tap()
        XCTAssertTrue(seen().hasSuffix("20d"),seen())
        pad.tap()
        XCTAssertTrue(seen().hasSuffix("d10"),seen())
        app.buttons["Sair"].tap()
        XCTAssertTrue(app.buttons["Adicionar por IP"].waitForExistence(timeout:8))
    }

    func testVideoControls() throws {
        guard let invitation = ProcessInfo.processInfo.environment["STREAM_LOOPBACK"] else {
            throw XCTSkip("Start with mobile/ios/session-ui.py and a simulator UDID")
        }
        continueAfterFailure = false
        let app = XCUIApplication()
        defer {
            app.terminate()
            XCUIDevice.shared.orientation = .portrait
        }
        app.launchEnvironment = ["STREAM_TEST_PAD":"1", "STREAM_TEST_TOKEN":invitation, "STREAM_AUDIO_PROBE":"1", "STREAM_TEST_ENERGY":"1"]
        // The phone chooses the rate, and not the computer.
        app.launchArguments = ["-videoMbps","5","-relative","YES","-hosts","()","-AppleLanguages","(pt-BR)","-AppleLocale","pt_BR"]
        app.launch()
        let controls = app.buttons["Controles"]
        XCTAssertTrue(controls.waitForExistence(timeout:20))
        let pad = app.descendants(matching:.any)["session.touchpad"].firstMatch
        XCTAssertTrue(pad.waitForExistence(timeout:8))
        pad.tap()
        XCTAssertEqual(pad.value as? String, "1,0")
        pad.twoFingerTap()
        XCTAssertEqual(pad.value as? String, "1,0,2,0")
        let start = pad.coordinate(withNormalizedOffset:CGVector(dx:0.3,dy:0.5))
        let end = pad.coordinate(withNormalizedOffset:CGVector(dx:0.7,dy:0.5))
        start.press(forDuration:0.02,thenDragTo:end)
        XCTAssertEqual(pad.value as? String, "1,0,2,0,0m,0")
        start.press(forDuration:0.65,thenDragTo:end)
        XCTAssertTrue((pad.value as? String ?? "").hasSuffix("1,1m,0"))
        controls.tap()
        let key = app.buttons["Tecla W"]
        XCTAssertTrue(key.waitForExistence(timeout:4))
        XCTAssertGreaterThanOrEqual(key.frame.width,44)
        XCTAssertGreaterThanOrEqual(key.frame.height,44)
        key.press(forDuration:0.3)
        app.buttons["Espaço"].tap()
        let padToggle = app.buttons["session.gamepad.toggle"]
        XCTAssertTrue(padToggle.waitForExistence(timeout:4))
        padToggle.tap()
        let padA = app.buttons["gamepad.A"]
        let padLT = app.buttons["gamepad.LT"]
        XCTAssertTrue(padA.waitForExistence(timeout:4))
        XCTAssertTrue(padLT.waitForExistence(timeout:4))
        XCTAssertGreaterThanOrEqual(padA.frame.width,44)
        XCTAssertGreaterThanOrEqual(padA.frame.height,44)
        XCTAssertGreaterThanOrEqual(padLT.frame.width,44)
        XCTAssertGreaterThanOrEqual(padLT.frame.height,44)
        padA.press(forDuration:0.2)
        padLT.tap()
        let diagnostics = app.buttons["session.metrics"]
        XCTAssertTrue(diagnostics.waitForExistence(timeout:8))
        diagnostics.tap()
        let rate = app.staticTexts["session.rate"]
        XCTAssertTrue(rate.waitForExistence(timeout:5))
        let reading = NSPredicate(format:"label CONTAINS 'fps'")
        wait(for:[expectation(for:reading,evaluatedWith:rate)],timeout:6)
        XCTAssertTrue(rate.label.contains("Medindo autonomia"))
        let target = app.staticTexts["session.target"]
        XCTAssertTrue(target.waitForExistence(timeout:5))
        XCTAssertTrue(target.label.contains("5000 kbps"),target.label)
        XCTAssertTrue(target.label.contains("Meta inicial do computador"))
        let stats = XCTAttachment(screenshot:XCUIScreen.main.screenshot())
        stats.name = "controles"
        stats.lifetime = .keepAlways
        add(stats)
        diagnostics.tap()
        let pause = app.buttons["Pausar neste aparelho"]
        XCTAssertTrue(pause.isHittable)
        pause.tap()
        let resume = app.buttons["Retomar sessão"]
        XCTAssertTrue(resume.waitForExistence(timeout:5))
        XCTAssertFalse(key.exists)
        XCTAssertFalse(padA.exists)
        XCTAssertFalse(controls.exists)
        XCTAssertFalse(diagnostics.exists)
        XCTAssertFalse(pad.exists)
        XCTAssertTrue(app.buttons["Sair"].isHittable)
        let paused = XCTAttachment(screenshot:XCUIScreen.main.screenshot())
        paused.name = "pausa"
        paused.lifetime = .keepAlways
        add(paused)
        resume.tap()
        XCTAssertTrue(controls.waitForExistence(timeout:5))
        XCTAssertFalse(key.exists)
        XCTAssertTrue(pad.waitForExistence(timeout:4))
        pad.twoFingerTap()
        XCTAssertEqual(pad.value as? String, "2,0")
        let fullscreen = app.buttons["Tela cheia"]
        fullscreen.tap()
        let reveal = app.buttons["Mostrar barra da sessão"]
        XCTAssertTrue(reveal.waitForExistence(timeout:5))
        XCTAssertFalse(key.exists)
        XCUIDevice.shared.orientation = .landscapeLeft
        let landscape = NSPredicate { _,_ in self.appFrameIsLandscape(app) }
        let rotated = expectation(for:landscape,evaluatedWith:app)
        wait(for:[rotated],timeout:8)
        XCTAssertTrue(reveal.wait(for:\.isHittable,toEqual:true,timeout:5))
        let attachment = XCTAttachment(screenshot:XCUIScreen.main.screenshot())
        attachment.name = "tela-cheia"
        attachment.lifetime = .keepAlways
        add(attachment)
        reveal.tap()
        XCTAssertTrue(controls.waitForExistence(timeout:5))
        pause.tap()
        XCTAssertTrue(resume.wait(for:\.isHittable,toEqual:true,timeout:5))
        XCTAssertTrue(app.buttons["Sair"].isHittable)
        let landscapePause = XCTAttachment(screenshot:XCUIScreen.main.screenshot())
        landscapePause.name = "pausa-horizontal"
        landscapePause.lifetime = .keepAlways
        add(landscapePause)
        app.buttons["Sair"].tap()
        XCTAssertTrue(app.buttons["Adicionar por IP"].waitForExistence(timeout:8))
        XCUIDevice.shared.orientation = .portrait
        app.buttons["Ajustes"].tap()
        let report = app.buttons["energy.open"]
        XCTAssertTrue(report.waitForExistence(timeout:5))
        report.tap()
        XCTAssertTrue(app.buttons["Salvar CSV"].waitForExistence(timeout:5))
        let measuredFPS = app.descendants(matching:.any)["energy.fps"].firstMatch
        XCTAssertTrue(measuredFPS.waitForExistence(timeout:5))
        XCTAssertTrue(measuredFPS.label.contains("fps") || (measuredFPS.value as? String)?.contains("fps") == true)
        app.buttons["Descartar medição"].tap()
        app.buttons["Descartar"].tap()
        XCTAssertTrue(app.switches["energy.arm"].waitForExistence(timeout:5))
    }
    func testOfflineTransfer() throws {
        guard let invitation = ProcessInfo.processInfo.environment["STREAM_LOOPBACK"] else {
            throw XCTSkip("Run session-ui.py with --transfer on a test simulator")
        }
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        let app = XCUIApplication()
        app.launchArguments = ["-hosts","()","-AppleLanguages","(pt-BR)","-AppleLocale","pt_BR"]
        defer { app.terminate() }
        let current = app.staticTexts["transfer.current"]
        let field = app.textFields["transfer.code"]
        func openOffline() {
            app.launchEnvironment = ["STREAM_UI_OFFLINE":"1"]
            app.launch()
            let settings = app.buttons["Ajustes"]
            XCTAssertTrue(settings.waitForExistence(timeout:15))
            settings.tap()
            let transfer = app.buttons["transfer.open"]
            XCTAssertTrue(transfer.waitForExistence(timeout:8))
            transfer.tap()
            XCTAssertTrue(current.waitForExistence(timeout:8))
        }
        func apply(_ code: String) {
            field.tap()
            field.typeText(code + "\n")
            let button = app.buttons["transfer.apply"]
            XCTAssertTrue(button.wait(for:\.isHittable,toEqual:true,timeout:8))
            button.tap()
            XCTAssertTrue(app.staticTexts["transfer.applied"].waitForExistence(timeout:5))
            XCTAssertEqual(current.label,code)
        }
        openOffline()
        let original = current.label
        XCTAssertTrue(original.hasPrefix("STREAM1-"))
        let imported = original == "STREAM1-10-6543210" ? "STREAM1-11-6012345" : "STREAM1-10-6543210"
        field.tap()
        field.typeText("STREAM1-01-0000000")
        XCTAssertTrue(app.descendants(matching:.any)["transfer.invalid"].waitForExistence(timeout:5))
        XCTAssertFalse(app.buttons["transfer.apply"].exists)
        XCTAssertEqual(current.label,original)
        field.typeText(String(repeating:XCUIKeyboardKey.delete.rawValue,count:18))
        apply(imported)
        app.buttons["Desfazer importação"].tap()
        XCTAssertEqual(current.label,original)
        apply(imported)
        app.terminate()
        app.launchEnvironment = ["STREAM_TEST_TOKEN":invitation,"STREAM_AUDIO_PROBE":"1"]
        app.launch()
        let controls = app.buttons["Controles"]
        XCTAssertTrue(controls.waitForExistence(timeout:20))
        controls.tap()
        let first = app.buttons["Tecla F"]
        let w = app.buttons["Tecla W"]
        XCTAssertTrue(first.waitForExistence(timeout:6))
        XCTAssertLessThan(first.frame.minX,w.frame.minX)
        first.press(forDuration:0.25)
        app.buttons["Sair"].tap()
        XCTAssertTrue(app.buttons["Adicionar por IP"].waitForExistence(timeout:10))
        app.terminate()
        openOffline()
        XCTAssertEqual(current.label,imported)
        apply(original)
    }
}
