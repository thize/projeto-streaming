import XCTest

final class TVHomeTests: XCTestCase {
    func testHomeOffersAddingByAddress() {
        let app = XCUIApplication()
        app.launchEnvironment["STREAM_UI_OFFLINE"] = "1"
        app.launchEnvironment["STREAM_TEST_PROFILES"] = UUID().uuidString
        app.launch()
        XCTAssertTrue(app.buttons["Adicionar por endereço"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["Qualidade"].exists)
    }
}
