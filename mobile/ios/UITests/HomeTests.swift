import XCTest

final class HomeTests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() {
        super.setUp()
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        app.launchEnvironment["STREAM_UI_OFFLINE"] = "1"
        app.launchEnvironment["STREAM_TEST_PROFILES"] = UUID().uuidString
        app.launchArguments = ["-AppleLanguages","(pt-BR)","-AppleLocale","pt_BR"]
    }

    override func tearDown() {
        XCUIDevice.shared.orientation = .portrait
        app.terminate()
        super.tearDown()
    }

    private func capture(_ name:String) {
        let attachment = XCTAttachment(screenshot:XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func backgroundAndReturn() {
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(app.wait(for:.runningBackground,timeout:5) || app.state == .runningBackgroundSuspended)
        app.activate()
        XCTAssertTrue(app.wait(for:.runningForeground,timeout:8))
    }

    func testBackgroundClearsManualPassword() {
        app.launchArguments += ["-hosts","()"]
        app.launch()
        let add = app.buttons["Adicionar por IP"]
        XCTAssertTrue(add.waitForExistence(timeout:10))
        add.tap()
        let address = app.textFields.firstMatch
        XCTAssertTrue(address.waitForExistence(timeout:5))
        address.tap()
        address.typeText("192.168.1.72")
        let guest = app.switches["Entrar com senha"].firstMatch
        let password = app.secureTextFields["Senha do computador"]
        let connect = app.buttons["Conectar"]
        guest.coordinate(withNormalizedOffset:CGVector(dx:0.93,dy:0.5)).tap()
        XCTAssertTrue(password.waitForExistence(timeout:5))
        let emptyValue = password.value as? String
        XCTAssertFalse(connect.isEnabled)
        password.tap()
        password.typeText("test-only-pass")
        XCTAssertTrue(connect.isEnabled)
        backgroundAndReturn()
        XCTAssertTrue(app.buttons["Cancelar"].waitForNonExistence(timeout:6))
        XCTAssertTrue(add.wait(for:\.isHittable,toEqual:true,timeout:8))
        add.tap()
        XCTAssertTrue(guest.waitForExistence(timeout:5))
        XCTAssertEqual(guest.value as? String, "0")
        XCTAssertFalse(password.exists)
        guest.coordinate(withNormalizedOffset:CGVector(dx:0.93,dy:0.5)).tap()
        XCTAssertTrue(password.waitForExistence(timeout:5))
        XCTAssertEqual(password.value as? String, emptyValue)
        XCTAssertFalse(connect.isEnabled)
    }

    func testManualReviewExpiresOnBackground() {
        app.launchArguments += ["-hosts","()"]
        app.launch()
        let settings = app.buttons["Ajustes"]
        XCTAssertTrue(settings.waitForExistence(timeout:10))
        settings.tap()
        let library = app.switches["session.library"].firstMatch
        XCTAssertTrue(library.waitForExistence(timeout:6))
        if !library.isHittable { app.swipeUp() }
        library.coordinate(withNormalizedOffset:CGVector(dx:0.92,dy:0.5)).tap()
        XCTAssertEqual(library.value as? String,"1")
        app.buttons["OK"].tap()
        let clear = app.buttons["access.clear"]
        XCTAssertTrue(clear.waitForExistence(timeout:6))
        app.buttons["Adicionar por IP"].tap()
        let address = app.textFields.firstMatch
        XCTAssertTrue(address.waitForExistence(timeout:5))
        address.tap()
        address.typeText("192.168.1.")
        let connect = app.buttons["Conectar"]
        XCTAssertFalse(connect.isEnabled)
        XCTAssertTrue(app.staticTexts["access.invalidIP"].waitForExistence(timeout:5))
        address.typeText("73:4343")
        XCTAssertTrue(connect.isEnabled)
        connect.tap()
        let details = app.staticTexts["review.ip"]
        XCTAssertTrue(details.waitForExistence(timeout:6))
        XCTAssertEqual(details.label,"192.168.1.73:4343")
        XCTAssertTrue(app.staticTexts["Biblioteca"].exists)
        backgroundAndReturn()
        XCTAssertTrue(details.waitForNonExistence(timeout:6))
        XCTAssertTrue(clear.waitForNonExistence(timeout:5))
        XCTAssertTrue(settings.wait(for:\.isHittable,toEqual:true,timeout:5))
    }

    func testReviewDestinationAndClearAccess() {
        app.launchArguments += ["-hosts","(192.168.1.72)"]
        app.launch()
        let settings = app.buttons["Ajustes"]
        XCTAssertTrue(settings.waitForExistence(timeout:10))
        settings.tap()
        let library = app.switches["session.library"].firstMatch
        XCTAssertTrue(library.waitForExistence(timeout:6))
        if !library.isHittable { app.swipeUp() }
        library.coordinate(withNormalizedOffset:CGVector(dx:0.92,dy:0.5)).tap()
        XCTAssertEqual(library.value as? String,"1")
        app.buttons["OK"].tap()
        let clear = app.buttons["access.clear"]
        XCTAssertTrue(clear.waitForExistence(timeout:6))
        let connect = app.buttons["Conectar"]
        connect.tap()
        let details = app.staticTexts["review.ip"]
        XCTAssertTrue(details.waitForExistence(timeout:6))
        XCTAssertEqual(details.label,"192.168.1.72")
        XCTAssertTrue(app.staticTexts["Biblioteca"].exists)
        app.buttons["Cancelar"].tap()
        XCTAssertTrue(clear.wait(for:\.isHittable,toEqual:true,timeout:5))
        XCTAssertFalse(app.buttons["access.removeMissing"].exists)
        clear.tap()
        XCTAssertTrue(clear.waitForNonExistence(timeout:5))
        connect.tap()
        XCTAssertTrue(app.buttons["access.removeMissing"].waitForExistence(timeout:6))
        XCTAssertFalse(app.alerts.firstMatch.exists)
    }

    func testBackgroundClearsNextSessionLibrary() {
        app.launchArguments += ["-hosts","()"]
        app.launch()
        let settings = app.buttons["Ajustes"]
        let toggle = app.switches["session.library"].firstMatch
        XCTAssertTrue(settings.waitForExistence(timeout:10))
        settings.tap()
        XCTAssertTrue(toggle.waitForExistence(timeout:6))
        if !toggle.isHittable { app.swipeUp() }
        XCTAssertEqual(toggle.value as? String, "0")
        toggle.coordinate(withNormalizedOffset:CGVector(dx:0.92,dy:0.5)).tap()
        XCTAssertEqual(toggle.value as? String, "1")
        app.buttons["OK"].tap()
        XCTAssertTrue(settings.wait(for:\.isHittable,toEqual:true,timeout:6))
        backgroundAndReturn()
        XCTAssertTrue(settings.wait(for:\.isHittable,toEqual:true,timeout:6))
        settings.tap()
        XCTAssertTrue(toggle.waitForExistence(timeout:6))
        if !toggle.isHittable { app.swipeUp() }
        XCTAssertEqual(toggle.value as? String, "0")
    }

    func testCancelledRegistration() {
        app.launchArguments += ["-hosts","()"]
        app.launchEnvironment["STREAM_UI_REGISTRATION"] = "cancelled"
        app.launch()
        let row = app.buttons["Personalizar 192.168.1.72"]
        XCTAssertTrue(row.waitForExistence(timeout:10))
        XCTAssertFalse(app.staticTexts["Compare o código"].exists)
        row.press(forDuration:1)
        let forget = app.buttons["Esquecer"]
        XCTAssertTrue(forget.waitForExistence(timeout:6))
        forget.tap()
        let confirm = app.buttons["Esquecer computador"]
        XCTAssertTrue(confirm.waitForExistence(timeout:5))
        confirm.tap()
        XCTAssertTrue(row.waitForNonExistence(timeout:5))
        XCTAssertFalse(app.buttons["Conectar"].exists)
        XCTAssertTrue(app.buttons["Adicionar por IP"].wait(for:\.isHittable,toEqual:true,timeout:5))
    }

    func testUnreadableRegistration() {
        app.launchArguments += ["-hosts","()"]
        app.launchEnvironment["STREAM_UI_REGISTRATION"] = "unreadable"
        app.launch()
        let message = app.staticTexts["O registro de 192.168.1.72 está ilegível. Remova o registro local para pedir acesso novamente."]
        let remove = app.buttons["access.removeMissing"]
        XCTAssertTrue(remove.waitForExistence(timeout:10))
        XCTAssertTrue(message.waitForExistence(timeout:5))
        XCTAssertFalse(app.staticTexts["Compare o código"].exists)
        remove.tap()
        let confirm = app.buttons["Esquecer computador"]
        XCTAssertTrue(confirm.waitForExistence(timeout:5))
        confirm.tap()
        XCTAssertTrue(remove.waitForNonExistence(timeout:5))
        XCTAssertTrue(message.waitForNonExistence(timeout:5))
        XCTAssertFalse(app.buttons["Personalizar 192.168.1.72"].exists)
        XCTAssertTrue(app.buttons["Adicionar por IP"].wait(for:\.isHittable,toEqual:true,timeout:5))
    }

    func testMissingRegistration() {
        app.launchArguments += ["-hosts","(192.168.1.72)"]
        app.launch()
        let connect = app.buttons["Conectar"]
        XCTAssertTrue(connect.waitForExistence(timeout:10))
        connect.tap()
        let remove = app.buttons["access.removeMissing"]
        XCTAssertTrue(remove.waitForExistence(timeout:6))
        XCTAssertFalse(app.staticTexts["Compare o código"].exists)
        backgroundAndReturn()
        XCTAssertTrue(remove.wait(for:\.isHittable,toEqual:true,timeout:8))
        XCTAssertFalse(app.staticTexts["Compare o código"].exists)
        remove.tap()
        let confirm = app.buttons["Esquecer computador"]
        XCTAssertTrue(confirm.waitForExistence(timeout:5))
        confirm.tap()
        XCTAssertTrue(remove.waitForNonExistence(timeout:5))
        XCTAssertTrue(connect.waitForNonExistence(timeout:5))
        XCTAssertTrue(app.buttons["Adicionar por IP"].isHittable)
    }

    func testManualAccess() {
        app.launchArguments += ["-hosts","()"]
        app.launch()
        let add = app.buttons["Adicionar por IP"]
        XCTAssertTrue(add.waitForExistence(timeout:10))
        XCTAssertTrue(add.isHittable)
        capture("computadores")
        add.tap()
        let connect = app.buttons["Conectar"]
        XCTAssertTrue(connect.waitForExistence(timeout:5))
        capture("adicionar")
        XCTAssertFalse(connect.isEnabled)
        let address = app.textFields.firstMatch
        address.tap()
        address.typeText("fd12::10")
        XCTAssertTrue(connect.isEnabled)
        let toggle = app.switches["Entrar com senha"].firstMatch
        toggle.coordinate(withNormalizedOffset:CGVector(dx:0.93,dy:0.5)).tap()
        XCTAssertTrue(app.secureTextFields["Senha do computador"].waitForExistence(timeout:4))
        XCTAssertFalse(connect.isEnabled)
        let password = app.secureTextFields.firstMatch
        password.tap()
        password.typeText("abc")
        XCTAssertFalse(connect.isEnabled)
        password.typeText("1")
        XCTAssertTrue(connect.isEnabled)
        capture("senha")
        password.typeText(" ")
        XCTAssertFalse(connect.isEnabled)
        password.typeText(XCUIKeyboardKey.delete.rawValue)
        XCTAssertTrue(connect.isEnabled)
        app.buttons["Cancelar"].tap()
        XCTAssertTrue(app.buttons["Cancelar"].waitForNonExistence(timeout:6))
        XCTAssertTrue(add.wait(for:\.isHittable,toEqual:true,timeout:8))
        add.tap()
        XCTAssertTrue(connect.waitForExistence(timeout:5))
        XCTAssertFalse(app.secureTextFields["Convite de sessão"].exists)
        let invitation = app.buttons["Já tenho um convite"]
        XCTAssertTrue(invitation.waitForExistence(timeout:5))
        invitation.tap()
        let field = app.secureTextFields["Convite de sessão"]
        XCTAssertTrue(field.waitForExistence(timeout:5))
        XCTAssertFalse(connect.isEnabled)
        field.tap()
        field.typeText("example.token")
        XCTAssertTrue(connect.isEnabled)
        invitation.tap()
        XCTAssertTrue(field.waitForNonExistence(timeout:4))
        XCTAssertTrue(connect.isEnabled)
        invitation.tap()
        XCTAssertTrue(field.waitForExistence(timeout:4))
        XCTAssertFalse(connect.isEnabled)
        app.buttons["Cancelar"].tap()
        XCTAssertTrue(app.buttons["Cancelar"].waitForNonExistence(timeout:6))
        XCTAssertTrue(add.wait(for:\.isHittable,toEqual:true,timeout:8))
        XCUIDevice.shared.orientation = .landscapeLeft
        let landscape = NSPredicate { _,_ in self.app.frame.width > self.app.frame.height }
        wait(for:[expectation(for:landscape,evaluatedWith:app)],timeout:8)
        capture("horizontal")
        XCTAssertTrue(app.buttons["Ajustes"].wait(for:\.isHittable,toEqual:true,timeout:6))
        app.buttons["Ajustes"].tap()
        XCTAssertTrue(app.switches["Ouvir áudio do computador"].firstMatch.waitForExistence(timeout:5))
        app.buttons["OK"].tap()
    }

    func testSavedPasswordAccess() {
        app.launchArguments += ["-hosts","(192.168.1.72,192.168.1.73,192.168.1.72)"]
        app.launch()
        let first = app.buttons["Personalizar 192.168.1.72"]
        XCTAssertTrue(first.waitForExistence(timeout:10))
        XCTAssertEqual(app.buttons.matching(identifier: "Personalizar 192.168.1.72").count,1)
        let row = app.buttons["Personalizar 192.168.1.73"]
        XCTAssertTrue(row.waitForExistence(timeout:6))
        row.press(forDuration:1)
        let password = app.buttons["Entrar com senha"]
        XCTAssertTrue(password.waitForExistence(timeout:6))
        password.tap()
        let field = app.secureTextFields["Senha do computador"]
        XCTAssertTrue(field.waitForExistence(timeout:5))
        XCTAssertEqual(app.textFields.firstMatch.value as? String, "192.168.1.73")
        XCTAssertFalse(app.buttons["Conectar"].firstMatch.isEnabled)
        app.buttons["Cancelar"].tap()
        XCTAssertTrue(first.waitForExistence(timeout:6))
    }

    func testPersonalization() {
        app.launchArguments += ["-hosts","(192.168.1.72,192.168.1.73)"]
        app.launch()
        let edit = app.buttons["Personalizar 192.168.1.72"]
        XCTAssertTrue(edit.waitForExistence(timeout:10))
        edit.tap()
        let name = app.textFields["Nome neste aparelho"]
        XCTAssertTrue(name.waitForExistence(timeout:5))
        name.tap()
        name.typeText("Estudio")
        app.buttons["Salvar"].tap()
        let custom = app.buttons["Personalizar Estudio"]
        XCTAssertTrue(custom.waitForExistence(timeout:5))
        XCTAssertTrue(app.buttons["Personalizar 192.168.1.73"].exists)
        capture("perfis")
        app.terminate()
        app.launch()
        XCTAssertTrue(custom.waitForExistence(timeout:10))
        custom.tap()
        XCTAssertTrue(name.waitForExistence(timeout:5))
        name.tap()
        name.typeText(String(repeating:XCUIKeyboardKey.delete.rawValue,count:7))
        app.buttons["Salvar"].tap()
        XCTAssertTrue(edit.waitForExistence(timeout:5))
    }
}
