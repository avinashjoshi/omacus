import XCTest

final class TypingTests: XCTestCase {
    @MainActor
    func testQuickCalculationLink() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        let editor = app.textViews["editor"]
        XCTAssertTrue(editor.waitForExistence(timeout: 15))
        app.buttons["New page"].tap()
        editor.typeText("17 + 25")
        XCTAssertTrue(app.buttons["copy-current"].wait(for: \.label, toEqual: "Copy 42", timeout: 10))
        app.open(try XCTUnwrap(URL(string: "omacus://quick?text=0")))
        XCTAssertTrue(editor.waitForExistence(timeout: 10))
        XCTAssertEqual(editor.value as? String, "17 + 25")
        let url = try XCTUnwrap(URL(string: "omacus://quick"))
        let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        settings.activate()
        XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 30))
        app.terminate()
        app.open(url)
        let back = app.buttons["Back to previous page"]
        XCTAssertTrue(back.waitForExistence(timeout: 15))
        editor.typeText("12")
        app.buttons["Multiply"].tap()
        editor.typeText("50")
        let current = app.buttons["copy-current"]
        XCTAssertTrue(current.wait(for: \.label, toEqual: "Copy 600", timeout: 10))
        back.tap()
        XCTAssertEqual(editor.value as? String, "17 + 25")
        app.buttons["Pages"].tap()
        settings.activate()
        XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 30))
        app.open(url)
        XCTAssertTrue(back.waitForExistence(timeout: 15))
        editor.typeText("18")
        app.buttons["Multiply"].tap()
        editor.typeText("24")
        XCTAssertTrue(current.wait(for: \.label, toEqual: "Copy 432", timeout: 10))
        XCTAssertTrue((editor.value as? String)?.hasSuffix("12 × 50\n18 × 24") == true)
        capture("quick-entry")
        current.tap()
        XCTAssertTrue(app.staticTexts["Copied"].waitForExistence(timeout: 5))
        back.tap()
        XCTAssertEqual(editor.value as? String, "17 + 25")
        editor.typeText("0")
        XCTAssertEqual(editor.value as? String, "17 + 250")
    }

    @MainActor
    func testBackgroundAndReopen() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        let editor = app.textViews["editor"]
        XCTAssertTrue(editor.waitForExistence(timeout: 15))
        app.buttons["New page"].tap()
        editor.typeText("12")
        app.buttons["Multiply"].tap()
        editor.typeText("50\n18")
        app.buttons["Multiply"].tap()
        editor.typeText("2")
        let current = app.buttons["copy-current"]
        XCTAssertTrue(current.waitForExistence(timeout: 10))
        editor.typeText("4")
        XCTAssertTrue(current.wait(for: \.label, toEqual: "Copy 432", timeout: 10))
        capture("typing")
        current.tap()
        XCTAssertTrue(app.staticTexts["Copied"].waitForExistence(timeout: 5))
        app.buttons["Done"].firstMatch.tap()
        app.buttons["New page"].tap()
        editor.typeText("37 + 4")
        XCUIDevice.shared.press(.home)
        if !app.wait(for: .runningBackground, timeout: 5), app.state == .runningForeground {
            let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
            settings.activate()
            XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 30))
        }
        let background = app.wait(for: .runningBackground, timeout: 10)
        XCTAssertTrue(background || app.state == .runningBackgroundSuspended,
                      "Expected a background scene before termination; state \(app.state.rawValue)")
        app.terminate()
        app.launch()
        XCTAssertTrue(editor.waitForExistence(timeout: 10))
        XCTAssertEqual(editor.value as? String, "37 + 4")
        app.buttons["Pages"].tap()
        let first = app.buttons["12 × 50"].firstMatch
        if !first.waitForExistence(timeout: 2) { app.buttons["Pages"].tap() }
        XCTAssertTrue(first.waitForExistence(timeout: 5))
        first.tap()
        XCTAssertEqual(editor.value as? String, "12 × 50\n18 × 24")
        let answer = app.buttons["answer-1"]
        XCTAssertTrue(answer.waitForExistence(timeout: 10))
        XCTAssertEqual(answer.label, "Copy 432")
        answer.tap()
        capture("reading")
    }

    @MainActor
    func testTypingThroughFold() throws {
        continueAfterFailure = false
        guard let hinge = XCUIDevice.shared.hinge else { throw XCTSkip("No hinge on this device") }
        guard #available(iOS 27.3, *) else {
            throw XCTSkip("The Duo 27.2 simulator reports that setting the hinge angle is unsupported")
        }
        let app = XCUIApplication()
        app.launch()
        let editor = app.textViews["editor"]
        XCTAssertTrue(editor.waitForExistence(timeout: 15))
        app.buttons["New page"].tap()
        editor.typeText("12")
        app.buttons["Multiply"].tap()
        editor.typeText("50\n18")
        app.buttons["Multiply"].tap()
        editor.typeText("2")
        capture("fold-start")
        hinge.angle = .pi
        let opened = try widthAfterTransition(editor)
        capture("open")
        hinge.angle = .pi / 2
        _ = try widthAfterTransition(editor)
        capture("partial")
        hinge.angle = 0
        let closed = try widthAfterTransition(editor)
        capture("closed")
        XCTAssertNotEqual(opened, closed)
        hinge.angle = .pi
        _ = try widthAfterTransition(editor)
        editor.typeText("4")
        let current = app.buttons["copy-current"]
        XCTAssertTrue(current.wait(for: \.label, toEqual: "Copy 432", timeout: 10))
        current.tap()
        XCTAssertTrue(app.staticTexts["Copied"].waitForExistence(timeout: 5))
        capture("reopened")
        hinge.angle = 0
    }

    @MainActor
    private func widthAfterTransition(_ editor: XCUIElement) throws -> CGFloat {
        RunLoop.current.run(until: Date().addingTimeInterval(1))
        XCTAssertTrue(editor.waitForExistence(timeout: 10))
        return editor.frame.width
    }

    @MainActor
    private func capture(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
