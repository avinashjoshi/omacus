import XCTest

final class TypingTests: XCTestCase {
    @MainActor
    func testJoinCopyEditOfflineAndRestart() async throws {
        continueAfterFailure = false
        let env = ProcessInfo.processInfo.environment
        guard let port = UInt16(env["OMACUS_UI_CONTROL"] ?? ""),
              let relay = UInt16(env["OMACUS_UI_RELAY"] ?? "") else { throw XCTSkip("Needs the UI peer") }
        func desktop(_ action: String) async throws {
            let url = try XCTUnwrap(URL(string: "http://127.0.0.1:\(port)/v1/\(action)"))
            let (_, response) = try await URLSession.shared.data(from: url)
            XCTAssertEqual((response as? HTTPURLResponse)?.statusCode, 200)
        }
        let app = XCUIApplication()
        let editor = app.textViews["editor"]
        let status = app.buttons["shared-status"]
        let book = UUID().uuidString
        func launch(_ target: UInt16) {
            app.launchEnvironment = ["OMACUS_TEST_BOOK": book, "OMACUS_TEST_CONTROL": String(port),
                                     "OMACUS_TEST_RELAY": String(target)]
            app.launch()
            XCTAssertTrue(editor.waitForExistence(timeout: 20))
        }
        launch(relay)
        XCTAssertEqual(editor.value as? String, "Ferry\n5 × 6")
        app.buttons["Pages"].tap()
        app.buttons["pages-sync"].tap()
        let code = app.secureTextFields["join-code"]
        XCTAssertTrue(code.waitForExistence(timeout: 10))
        capture("join")
        code.tap()
        code.typeText("EXAMPLE")
        app.buttons["Request to join"].tap()
        XCTAssertTrue(app.staticTexts["Waiting for approval…"].waitForExistence(timeout: 15))
        capture("compare-example")
        try await desktop("approve")
        let match = app.buttons["They match"]
        XCTAssertTrue(match.waitForExistence(timeout: 15))
        match.tap()
        XCTAssertTrue(app.buttons["Join without copying"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["choose-local-quick-calculation"].exists)
        let ferry = app.buttons["choose-ferry"]
        let personal = app.buttons["choose-private_note"]
        XCTAssertFalse(ferry.isSelected)
        XCTAssertFalse(personal.isSelected)
        ferry.tap()
        XCTAssertTrue(ferry.isSelected)
        XCTAssertFalse(personal.isSelected)
        capture("choose")
        app.buttons["Join and copy 1 page"].tap()
        XCTAssertTrue(status.wait(for: \.label, toEqual: "Exchanged", timeout: 20))
        try await desktop("return")
        app.terminate()

        launch(0)
        XCTAssertEqual(editor.value as? String, "Ferry\n5 × 6")
        app.buttons["Pages"].tap()
        app.buttons["shared-ferry"].tap()
        XCTAssertTrue(status.wait(for: \.label, toEqual: "Saved here", timeout: 10))
        editor.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.55)).tap()
        editor.typeText("\n18")
        app.buttons["Multiply"].tap()
        editor.typeText("2")
        let current = app.buttons["copy-current"]
        XCTAssertTrue(current.wait(for: \.label, toEqual: "Copy 36", timeout: 10))
        XCTAssertTrue(status.wait(for: \.label, toEqual: "Pending", timeout: 10))
        app.terminate()
        launch(0)
        capture("reopened")
        XCTAssertEqual(editor.value as? String, "Ferry\n5 × 6\n18 × 2")
        XCTAssertEqual(status.label, "Pending")
        XCTAssertTrue(current.wait(for: \.label, toEqual: "Copy 36", timeout: 10))
        editor.typeText("4")
        XCTAssertEqual(editor.value as? String, "Ferry\n5 × 6\n18 × 24")
        XCTAssertTrue(current.wait(for: \.label, toEqual: "Copy 432", timeout: 10))
        current.tap()
        XCTAssertTrue(app.staticTexts["Copied"].waitForExistence(timeout: 5))
        XCTAssertTrue(status.wait(for: \.label, toEqual: "Pending", timeout: 10))
        capture("offline-edit")
        status.tap()
        app.buttons["Sync now"].tap()
        XCTAssertTrue(app.buttons["Try again"].waitForExistence(timeout: 20))
        capture("offline-retry")
        app.terminate()

        launch(relay)
        XCTAssertEqual(editor.value as? String, "Ferry\n5 × 6\n18 × 24")
        XCTAssertEqual(status.label, "Pending")
        app.buttons["Pages"].tap()
        XCTAssertTrue(app.buttons["local-ferry"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["shared-ferry"].isHittable)
        capture("page-groups")
        app.buttons["shared-ferry"].tap()
        XCTAssertTrue(status.wait(for: \.label, toEqual: "Pending", timeout: 10))
        XCTAssertEqual(editor.value as? String, "Ferry\n5 × 6\n18 × 24")
        app.buttons["Pages"].tap()
        app.buttons["local-ferry"].tap()
        XCTAssertEqual(editor.value as? String, "Ferry\n5 × 6")
        app.buttons["Pages"].tap()
        app.buttons["shared-ferry"].tap()
        XCTAssertEqual(editor.value as? String, "Ferry\n5 × 6\n18 × 24")
        status.tap()
        app.buttons["Sync now"].tap()
        XCTAssertTrue(app.staticTexts["Exchanged"].waitForExistence(timeout: 20))
        try await desktop("edited")
        app.buttons["Done"].firstMatch.tap()
        app.buttons["Pages"].tap()
        app.buttons["shared-map"].tap()
        XCTAssertEqual(editor.value as? String, "Map\nroute 7")
    }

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
        func reopenQuick(after suffix: String) {
            XCUIDevice.shared.system.open(url)
            XCTAssertTrue(app.wait(for: .runningForeground, timeout: 15))
            let nextLine = NSPredicate(format: "identifier == %@ AND value ENDSWITH %@", "editor", suffix + "\n")
            XCTAssertTrue(app.textViews.matching(nextLine).firstMatch.waitForExistence(timeout: 15))
        }
        let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        settings.activate()
        XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 30))
        app.terminate()
        app.open(url)
        let back = app.buttons["Back to previous page"]
        XCTAssertTrue(back.waitForExistence(timeout: 15))
        editor.typeText("12")
        capture("quick-cold")
        app.buttons["Multiply"].tap()
        editor.typeText("50")
        let current = app.buttons["copy-current"]
        XCTAssertTrue(current.wait(for: \.label, toEqual: "Copy 600", timeout: 10))
        back.tap()
        XCTAssertEqual(editor.value as? String, "17 + 25")
        app.buttons["Pages"].tap()
        settings.activate()
        XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 30))
        reopenQuick(after: "12 × 50")
        XCTAssertTrue(back.waitForExistence(timeout: 15))
        editor.typeText("18")
        XCTAssertTrue((editor.value as? String)?.hasSuffix("12 × 50\n18") == true)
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
        let done = app.buttons["Done"].firstMatch
        done.tap()
        XCTAssertFalse(done.exists)
        settings.activate()
        XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 30))
        let background = app.wait(for: .runningBackground, timeout: 10)
        XCTAssertTrue(background || app.state == .runningBackgroundSuspended,
                      "Expected a background scene before Quick; state \(app.state.rawValue)")
        reopenQuick(after: "18 × 24")
        XCTAssertTrue(back.waitForExistence(timeout: 15))
        editor.typeText("9")
        XCTAssertTrue((editor.value as? String)?.hasSuffix("18 × 24\n9") == true)
        capture("quick-background")
        reopenQuick(after: "18 × 24\n9")
        editor.typeText("7")
        XCTAssertTrue((editor.value as? String)?.hasSuffix("18 × 24\n9\n7") == true)
        done.tap()
        settings.activate()
        XCTAssertTrue(settings.wait(for: .runningForeground, timeout: 30))
        app.activate()
        XCTAssertTrue(app.wait(for: .runningForeground, timeout: 15))
        XCTAssertTrue(back.waitForExistence(timeout: 15))
        XCTAssertTrue(back.wait(for: \.isHittable, toEqual: true, timeout: 15))
        XCTAssertFalse(done.exists)
        back.tap()
        XCTAssertEqual(editor.value as? String, "17 + 250")
        editor.typeText("1")
        XCTAssertEqual(editor.value as? String, "17 + 2501")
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
        let privacy = app.descendants(matching: .any)["pages-privacy"]
        XCTAssertTrue(privacy.waitForExistence(timeout: 5))
        XCTAssertEqual(privacy.label, "Privacy policy")
        XCTAssertTrue(privacy.isHittable)
        XCTAssertGreaterThanOrEqual(privacy.frame.height, 44)
        capture("pages-privacy")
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
