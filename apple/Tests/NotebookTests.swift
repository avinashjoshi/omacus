import XCTest
import SwiftUI
@testable import Omacus

final class NotebookTests: XCTestCase {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        .appendingPathComponent("Notebook.plist")

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }

    func testLibraryRoundTripAndFreshness() async throws {
        let library = Library(url: url)
        var state = try await library.open()
        state.pages[0].text = "12 × 50\n18 × 24\n5 ft 11 in in cm\n// 🍊 café\n1 / 3\n"
        state.selection = NSRange(location: 12, length: 2)
        let answers = try await library.calculate(state)
        XCTAssertEqual(answers.lines, ["600", "432", "180.34 cm", nil, "0.33", nil])
        state.pages.append(Page(text: "8 + 1"))
        state.index = 1
        XCTAssertNil(answers.value(1, in: state))
        state.revision += 1
        try await library.save(state)
        var restored = try await Library(url: url).open()
        XCTAssertEqual(restored.page.id, state.page.id)
        XCTAssertEqual(restored.page.text, "8 + 1")
        restored.index = 0
        XCTAssertEqual(restored.page.text, state.pages[0].text)
        XCTAssertEqual(restored.selection, NSRange(location: 12, length: 2))
        state.index = 0
        XCTAssertNil(answers.value(1, in: state))
    }

    func testLocalClockUsesDeviceOffsetOnTheRequestedDate() async throws {
        let library = Library(url: url)
        var state = try await library.open()
        let local = DateFormatter()
        local.locale = Locale(identifier: "en_US_POSIX")
        local.timeZone = .autoupdatingCurrent
        var lines: [String] = []
        var expected: [String] = []
        for day in ["2024-01-15", "2024-07-15"] {
            let noon = try XCTUnwrap(ISO8601DateFormatter().date(from: "\(day)T12:00:00Z"))
            lines.append("\(day) noon UTC in local")
            local.dateFormat = "h:mm a xxx"
            expected.append(local.string(from: noon))
            local.dateFormat = "yyyy-MM-dd h:mma"
            lines.append("\(local.string(from: noon)) local in UTC")
            expected.append("12:00 PM UTC")
        }
        state.pages[0].text = lines.joined(separator: "\n")
        let answers = try await library.calculate(state)
        XCTAssertEqual(answers.lines.map { $0?.components(separatedBy: ",").first }, expected)
    }

    func testBadLibraryIsNotReset() async throws {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(),
                                                withIntermediateDirectories: true)
        let data = Data("not a library".utf8)
        try data.write(to: url)
        do {
            _ = try await Library(url: url).open()
            XCTFail("Unreadable notebook was accepted")
        } catch {
            XCTAssertEqual(try Data(contentsOf: url), data)
        }
    }

    @MainActor
    func testWidgetAndRoute() throws {
        let plugins = try XCTUnwrap(Bundle.main.builtInPlugInsURL)
        let widget = try XCTUnwrap(Bundle(url: plugins.appendingPathComponent("QuickWidget.appex")))
        let info = try XCTUnwrap(widget.infoDictionary?["NSExtension"] as? [String: Any])
        XCTAssertEqual(info["NSExtensionPointIdentifier"] as? String, "com.apple.widgetkit-extension")
        XCTAssertNotNil(QuickCalculation.icon(in: widget))
        XCTAssertNotNil(QuickCalculation.icon(in: .main))
        XCTAssertTrue(QuickCalculation.matches(try XCTUnwrap(URL(string: "omacus://quick"))))
        for invalid in ["https://quick", "omacus:quick", "omacus://page", "omacus://quick/",
                        "omacus://quick/write", "omacus://quick?text=42", "omacus://quick#1",
                        "omacus://user@quick", "omacus://quick:80", "omacus://%71uick"] {
            XCTAssertFalse(QuickCalculation.matches(try XCTUnwrap(URL(string: invalid))), invalid)
        }
        for scheme in [ColorScheme.light, .dark] {
            let view = QuickCalculation()
                .padding(Theme.inset)
                .frame(width: 160, height: 160)
                .background(Color(Theme.bg))
                .environment(\.colorScheme, scheme)
            let renderer = ImageRenderer(content: view)
            renderer.scale = 3
            let shot = XCTAttachment(image: try XCTUnwrap(renderer.uiImage))
            shot.name = scheme == .light ? "widget-light" : "widget-dark"
            shot.lifetime = .keepAlways
            add(shot)
        }
    }

    @MainActor
    func testQuickCalculationReusesPageAndRestoresCaret() async throws {
        let library = Library(url: url)
        var original = try await library.open()
        original.pages[0].text = "Quick calculation\n// 🍊\n12 + 9"
        original.selection = NSRange(location: original.page.text.utf16.count - 1, length: 0)
        try await library.save(original)

        let workspace = Workspace(library: Library(url: url))
        workspace.startQuickCalculation()
        workspace.startQuickCalculation()
        await workspace.open()
        XCTAssertEqual(workspace.state.pages.count, 2)
        XCTAssertEqual(workspace.state.page.text, "")
        XCTAssertEqual(workspace.state.returnID, original.page.id)
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = try XCTUnwrap(scene.keyWindow)
        let presenter = try XCTUnwrap(window.rootViewController)
        let parent = UIViewController()
        parent.modalPresentationStyle = .overFullScreen
        var presented = false
        presenter.present(parent, animated: false) { presented = true }
        try await waitFor { presented }
        let controller = UIHostingController(rootView: NotebookView(workspace: workspace))
        parent.addChild(controller)
        parent.view.addSubview(controller.view)
        controller.didMove(toParent: parent)
        defer {
            controller.view.endEditing(true)
            parent.dismiss(animated: false)
        }
        controller.view.frame = CGRect(x: 0, y: 0, width: 375, height: 400)
        controller.view.layoutIfNeeded()
        try await waitFor { workspace.editor?.isFirstResponder == true }
        let editor = try XCTUnwrap(workspace.editor)
        XCTAssertTrue(presenter.presentedViewController === parent)
        XCTAssertTrue(editor.window === window && window.isKeyWindow)
        editor.insertText("12 × 50")
        await workspace.calculation?.value
        let first = workspace.state.revision
        XCTAssertEqual(workspace.answers?.value(0, in: workspace.state), "600")
        editor.selectedRange = NSRange(location: 1, length: 0)
        workspace.startQuickCalculation()
        try await waitFor { editor.text == "12 × 50\n" }
        XCTAssertTrue(editor.isFirstResponder)
        editor.selectedRange = NSRange(location: 1, length: 0)
        workspace.startQuickCalculation()
        try await waitFor { editor.selectedRange.location == 8 }
        XCTAssertTrue(editor.isFirstResponder)
        XCTAssertEqual(editor.selectedRange, NSRange(location: 8, length: 0))
        XCTAssertEqual(editor.text, "12 × 50\n")
        XCTAssertEqual(workspace.state.pages.count, 2)
        UIPasteboard.general.string = "unchanged"
        workspace.copy(0, revision: first)
        XCTAssertEqual(UIPasteboard.general.string, "unchanged")
        editor.insertText("18 × 24")
        await workspace.calculation?.value
        XCTAssertEqual(workspace.answers?.lines, ["600", "432"])
        workspace.copy(workspace.line, revision: workspace.state.revision)
        XCTAssertEqual(UIPasteboard.general.string, "432")
        editor.resignFirstResponder()
        try await waitFor { !workspace.editing && workspace.copied == nil }
        for style in [UIUserInterfaceStyle.light, .dark] {
            controller.overrideUserInterfaceStyle = style
            controller.view.layoutIfNeeded()
            await nextFrame()
            let image = UIGraphicsImageRenderer(bounds: controller.view.bounds).image { _ in
                controller.view.drawHierarchy(in: controller.view.bounds, afterScreenUpdates: true)
            }
            let shot = XCTAttachment(image: image)
            shot.name = style == .light ? "quick-light" : "quick-dark"
            shot.lifetime = .keepAlways
            add(shot)
        }
        controller.overrideUserInterfaceStyle = .unspecified
        workspace.flush()
        await workspace.write?.value
        let reopened = try await Library(url: url).open()
        XCTAssertEqual(reopened.page.id, original.page.id)
        XCTAssertEqual(reopened.selection, original.selection)
        XCTAssertEqual(reopened.pages.first { $0.id == Page.quickID }?.text, "12 × 50\n18 × 24")
        workspace.returnToPage()
        try await waitFor { editor.text == original.page.text && editor.isFirstResponder }
        XCTAssertEqual(editor.selectedRange, original.selection)
        XCTAssertTrue(editor.isFirstResponder)
        editor.insertText("1")
        XCTAssertEqual(editor.text, "Quick calculation\n// 🍊\n12 + 19")
        editor.resignFirstResponder()
        workspace.flush()
        await workspace.write?.value
    }

    @MainActor
    func testQuickCalculationWaitsForItsKeyWindow() async throws {
        let workspace = Workspace(library: Library(url: url))
        workspace.startQuickCalculation()
        workspace.startQuickCalculation()
        await workspace.open()
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let original = try XCTUnwrap(scene.keyWindow)
        let window = UIWindow(windowScene: scene)
        let host = UIViewController()
        window.rootViewController = host
        window.isHidden = false
        defer {
            original.makeKey()
            window.isHidden = true
        }

        let pane = EditorPane(workspace)
        pane.display(workspace.state.page, answers: nil, copied: nil, quickEntry: workspace.quickEntry)
        pane.frame = host.view.bounds
        host.view.addSubview(pane)
        XCTAssertTrue(original.isKeyWindow)
        XCTAssertFalse(pane.editor.isFirstResponder)
        window.endEditing(true)
        XCTAssertTrue(workspace.editing)
        window.makeKey()
        XCTAssertTrue(window.isKeyWindow)
        XCTAssertTrue(pane.editor.isFirstResponder)
        XCTAssertTrue(pane.editor.resignFirstResponder())
        original.makeKey()
        window.makeKey()
        XCTAssertFalse(pane.editor.isFirstResponder)
        XCTAssertFalse(workspace.editing)
        workspace.flush()
        await workspace.write?.value
    }

    @MainActor
    func testFailedWriteRetainsEditForRetry() async throws {
        let workspace = Workspace(library: Library(url: url))
        await workspace.open()
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        workspace.edit("2 + 2", selection: NSRange(location: 5, length: 0))
        workspace.flush()
        await workspace.write?.value
        XCTAssertTrue(workspace.saveFailed)
        try FileManager.default.removeItem(at: url)
        workspace.flush()
        await workspace.write?.value
        XCTAssertFalse(workspace.saveFailed)
        let reopened = try await Library(url: url).open()
        XCTAssertEqual(reopened.page.text, "2 + 2")
    }

    @MainActor
    func testRapidEditsCopyAndFlushOnlyTheLatestRevision() async throws {
        let workspace = Workspace(library: Library(url: url))
        await workspace.open()
        _ = try XCTUnwrap(workspace.state.pages.first)
        for factor in [12, 34, 56, 78] {
            let stale = workspace.state.revision
            UIPasteboard.general.string = "unchanged"
            let text = "12 × 50\n\(factor) × 3"
            for end in text.indices {
                let prefix = String(text[...end])
                workspace.edit(prefix, selection: NSRange(location: prefix.utf16.count, length: 0))
                await Task.yield()
            }
            workspace.flush()
            workspace.copy(1, revision: stale)
            XCTAssertEqual(UIPasteboard.general.string, "unchanged")
            await workspace.calculation?.value
            workspace.copy(workspace.line, revision: workspace.state.revision)
            XCTAssertEqual(UIPasteboard.general.string, String(factor * 3))
            await workspace.write?.value
            XCTAssertFalse(workspace.saveFailed)
            let reopened = try await Library(url: url).open()
            XCTAssertEqual(reopened.page.text, text)
            XCTAssertEqual(reopened.selection, workspace.state.selection)
        }
    }

    func testReservedAreas() {
        let size = CGSize(width: 800, height: 680)
        let vertical = CGRect(x: 390, y: 0, width: 20, height: 680)
        let book = Regions(division: vertical).panes(in: size, collapsed: false)
        XCTAssertEqual(book.sidebar?.maxX, 390)
        XCTAssertEqual(book.page.minX, 410)
        let horizontal = CGRect(x: 0, y: 320, width: 800, height: 20)
        let laptop = Regions(division: horizontal).panes(in: size, collapsed: false)
        XCTAssertFalse(laptop.page.intersects(horizontal))
        let camera = CGRect(x: 770, y: 0, width: 30, height: 120)
        let flat = Regions(occlusions: [camera]).panes(in: size, collapsed: true)
        XCTAssertFalse(flat.page.intersects(camera))
        XCTAssertNil(flat.sidebar)
    }

    @MainActor
    func testResizeWhileTypingAndPasteFreshResult() async throws {
        let workspace = Workspace(library: Library(url: url))
        await workspace.open()
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = try XCTUnwrap(scene.keyWindow)
        let presenter = try XCTUnwrap(window.rootViewController)
        let parent = UIViewController()
        parent.modalPresentationStyle = .overFullScreen
        let controller = UIHostingController(rootView: NotebookView(workspace: workspace))
        parent.addChild(controller)
        parent.view.addSubview(controller.view)
        controller.didMove(toParent: parent)
        presenter.present(parent, animated: false)
        defer {
            controller.view.endEditing(true)
            parent.dismiss(animated: false)
        }
        let scale = min(1, window.bounds.width / 820, window.bounds.height / 580)
        controller.view.layer.anchorPoint = .zero
        controller.view.frame = CGRect(x: 0, y: 0, width: 375, height: 580)
        controller.view.transform = CGAffineTransform(scaleX: scale, y: scale)
        controller.view.layoutIfNeeded()
        try await waitFor { workspace.editor?.window != nil }
        let editor = try XCTUnwrap(workspace.editor)
        XCTAssertTrue(editor.window === window && window.isKeyWindow)
        try await typeAndResize(editor, in: controller, window: window, workspace: workspace)
        editor.insertText("\n5 ft 11 in in cm\n1234567890 * -1234567890\n// 🍊 café")
        await workspace.calculation?.value
        XCTAssertEqual(workspace.answers?.lines.count, 6)
        editor.resignFirstResponder()
        controller.view.transform = .identity
        try await checkReadingLayoutAndCopy(editor, in: controller, workspace: workspace)
    }

    @MainActor
    private func typeAndResize(_ editor: PageEditor, in controller: UIViewController,
                               window: UIWindow, workspace: Workspace) async throws {
        let ended = NotificationCenter.default.addObserver(
            forName: UITextView.textDidEndEditingNotification, object: editor, queue: nil
        ) { _ in
            XCTFail("Editing ended before pasting the current answer")
        }
        defer { NotificationCenter.default.removeObserver(ended) }
        XCTAssertTrue(editor.becomeFirstResponder())
        editor.insertText("12 × 50")
        await workspace.calculation?.value
        XCTAssertEqual(workspace.answers?.lines, ["600"])
        let stale = workspace.state.revision
        UIPasteboard.general.string = "unchanged"
        editor.insertText("\n18 × 24")
        workspace.copy(0, revision: stale)
        XCTAssertEqual(UIPasteboard.general.string, "unchanged")
        await workspace.calculation?.value
        XCTAssertEqual(workspace.answers?.lines, ["600", "432"])
        let caret = NSRange(location: 14, length: 0)
        editor.selectedRange = caret
        let vertical = Regions(division: CGRect(x: 390, y: 0, width: 20, height: 580))
        let horizontal = Regions(division: CGRect(x: 0, y: 280, width: 820, height: 20))
        XCTAssertTrue(editor.isFirstResponder, "Lost focus before the first resize")
        for pass in 1...2 {
            for (width, regions) in [(820, Regions()), (820, vertical), (820, horizontal),
                                     (320, Regions()), (680, Regions()), (375, Regions())] {
                controller.view.bounds.size.width = CGFloat(width)
                workspace.regions = regions
                controller.view.layoutIfNeeded()
                await nextFrame()
                XCTAssertTrue(workspace.editor === editor)
                XCTAssertTrue(editor.window === window && window.isKeyWindow, "Not in the key window on pass \(pass)")
                XCTAssertTrue(editor.isFirstResponder, "Lost focus at \(width)pt, \(regions), pass \(pass)")
                XCTAssertEqual(editor.selectedRange, caret)
                let position = try XCTUnwrap(editor.selectedTextRange?.start)
                let cursor = editor.convert(editor.caretRect(for: position), to: window)
                XCTAssertTrue(window.bounds.contains(cursor), "Off-screen caret \(cursor) at \(width)pt")
            }
        }
        editor.insertText("0")
        XCTAssertEqual(editor.text, "12 × 50\n18 × 204")
        editor.deleteBackward()
        await workspace.calculation?.value
        XCTAssertEqual(workspace.answers?.lines, ["600", "432"])
        workspace.copy(workspace.line, revision: workspace.state.revision)
        XCTAssertEqual(UIPasteboard.general.string, "432")
        editor.selectedRange = NSRange(location: 15, length: 0)
        editor.insertText("\n")
        let pasted = UIApplication.shared.sendAction(#selector(UIResponderStandardEditActions.paste(_:)),
                                                   to: nil, from: nil, for: nil)
        XCTAssertTrue(pasted, "The key window could not route Paste to the editor")
        try await waitFor { editor.text == "12 × 50\n18 × 24\n432" }
    }

    @MainActor
    private func checkReadingLayoutAndCopy(_ editor: PageEditor, in controller: UIViewController,
                                          workspace: Workspace) async throws {
        let pane = try XCTUnwrap(editor.superview as? EditorPane)
        try await waitFor { pane.subviews.compactMap { $0 as? UIButton }.count == 5 }
        for style in [UIUserInterfaceStyle.light, .dark] {
            controller.overrideUserInterfaceStyle = style
            for width in [320, 820] {
                controller.view.frame.size.width = CGFloat(width)
                controller.view.layoutIfNeeded()
                await nextFrame()
                let buttons = pane.subviews.compactMap { $0 as? UIButton }.sorted { $0.frame.minY < $1.frame.minY }
                XCTAssertEqual(buttons.count, 5)
                for button in buttons {
                    let label = try XCTUnwrap(button.titleLabel)
                    XCTAssertGreaterThanOrEqual(button.frame.height, 44)
                    XCTAssertLessThanOrEqual(label.sizeThatFits(
                        CGSize(width: label.bounds.width, height: .greatestFiniteMagnitude)).height,
                        label.bounds.height + 1)
                }
                for (a, b) in zip(buttons, buttons.dropFirst()) {
                    XCTAssertLessThanOrEqual(a.frame.maxY, b.frame.minY + 1)
                }
                let image = UIGraphicsImageRenderer(bounds: controller.view.bounds).image { _ in
                    controller.view.drawHierarchy(in: controller.view.bounds, afterScreenUpdates: true)
                }
                let shot = XCTAttachment(image: image)
                shot.name = "\(style == .light ? "light" : "dark")-\(width)"
                shot.lifetime = .keepAlways
                add(shot)
            }
        }
        let copy = try XCTUnwrap(pane.subviews.first { $0.accessibilityIdentifier == "answer-3" } as? UIButton)
        copy.sendActions(for: .touchUpInside)
        XCTAssertEqual(UIPasteboard.general.string, "180.34 cm")
        workspace.copy(4, revision: workspace.state.revision)
        XCTAssertEqual(UIPasteboard.general.string, "-1,524,157,875,019,052,100")
        UIPasteboard.general.string = "\r\n1 / 3"
        XCTAssertTrue(editor.becomeFirstResponder())
        editor.selectedRange = NSRange(location: editor.textStorage.length, length: 0)
        editor.paste(nil)
        try await waitFor { editor.text.hasSuffix("\n1 / 3") }
        XCTAssertFalse(editor.text.utf8.contains(13))
        await workspace.calculation?.value
        workspace.copy(6, revision: workspace.state.revision)
        XCTAssertEqual(UIPasteboard.general.string, "0.33")
    }

    @MainActor
    private func waitFor(_ condition: () -> Bool) async throws {
        let limit = ContinuousClock.now + .seconds(45)
        while !condition() {
            guard ContinuousClock.now < limit else { throw URLError(.timedOut) }
            await nextFrame()
        }
    }

    @MainActor
    private func nextFrame() async {
        await withCheckedContinuation { continuation in
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { continuation.resume() }
        }
    }
}
