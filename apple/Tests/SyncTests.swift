import Security
import SwiftUI
import XCTest
@testable import Omacus

#if SIGNATURE_FIXTURE
final class SignatureTests: XCTestCase {
    func testPortableSignatures() {
        XCTAssertEqual(check_mobile_signatures(), 1)
    }
}
#endif

final class SyncTests: XCTestCase {
    private let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    private let account = UUID().uuidString
    private var store: SyncStore {
        SyncStore(directory: root.appendingPathComponent("Sync"), account: account)
    }

    private var lookup: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "com.omacus.sync.v1",
         kSecAttrAccount as String: account]
    }

    override func tearDownWithError() throws {
        SecItemDelete(lookup as CFDictionary)
        try? FileManager.default.removeItem(at: root)
    }

    func testDeviceOnlyKeyAndTamperStopWithoutReplacement() throws {
        let plain = Data("disposable checkpoint".utf8)
        let original = try store.save(plain, replacing: nil)
        XCTAssertTrue(try store.open(original) == plain)
        XCTAssertNil(original.range(of: plain))
        let attrs = try store.directory.resourceValues(forKeys: [.isExcludedFromBackupKey])
        XCTAssertTrue(attrs.isExcludedFromBackup == true)
        var item = lookup
        item[kSecReturnAttributes as String] = true
        var result: CFTypeRef?
        XCTAssertEqual(SecItemCopyMatching(item as CFDictionary, &result), errSecSuccess)
        let attributes = result as? [String: Any]
        XCTAssertTrue(attributes?[kSecAttrAccessible as String] as? String ==
                      kSecAttrAccessibleWhenUnlockedThisDeviceOnly as String)
        var corrupted = original
        corrupted[0] ^= 1
        try corrupted.write(to: store.file, options: [.atomic, .completeFileProtection])
        XCTAssertThrowsError(try store.open(corrupted))
        XCTAssertThrowsError(try store.save(plain, replacing: corrupted))
        XCTAssertTrue(try store.read() == corrupted)
        try original.write(to: store.file, options: [.atomic, .completeFileProtection])
        XCTAssertEqual(SecItemDelete(lookup as CFDictionary), errSecSuccess)
        XCTAssertThrowsError(try store.open(original))
        XCTAssertThrowsError(try store.save(plain, replacing: original))
        XCTAssertTrue(try store.read() == original)
        XCTAssertEqual(SecItemCopyMatching(item as CFDictionary, &result), errSecItemNotFound)
    }

    func testPositionIsSealedAlongsideUnchangedCheckpoint() throws {
        let plain = Data("disposable checkpoint".utf8)
        let old = try store.save(plain, replacing: nil)
        XCTAssertNil(try store.record(old).position)
        let position = SharedPosition(id: "ferry-terminal", selection: NSRange(location: 6, length: 2),
                                      editing: true)
        let sealed = try store.save(plain, position: position, replacing: old)
        XCTAssertNil(sealed.range(of: Data(position.id.utf8)))
        XCTAssertNil(sealed.range(of: plain))
        XCTAssertEqual(try store.record(sealed).position, position)
        XCTAssertTrue(try store.record(sealed).checkpoint == plain)
        XCTAssertThrowsError(try store.save(plain, replacing: old))
        XCTAssertTrue(try store.read() == sealed)
    }

    private func expect(_ failure: SyncFailure, _ work: () async throws -> Void,
                        line: UInt = #line) async throws {
        do {
            try await work()
            XCTFail("Operation should have stopped", line: line)
        } catch let error as SyncFailure {
            XCTAssertEqual(error, failure, line: line)
        }
    }

    func testForegroundExchangeWithDesktop() async throws {
        guard let raw = ProcessInfo.processInfo.environment["OMACUS_PEER_PORT"],
              let port = UInt16(raw) else { throw XCTSkip("Needs the desktop fixture") }
        let control = SyncRelay(loopback: port)
        @discardableResult
        func desktop(_ action: String) throws -> Data {
            let (status, data) = try control.send(method: "GET", path: "/v1/" + action,
                                                  headers: [], body: Data())
            guard status == 200 else { throw SyncFailure.http }
            return data
        }
        XCTAssertThrowsError(try desktop("redirect"))
        XCTAssertThrowsError(try desktop("large"))
        struct Invitation: Decodable {
            let code: String
            let port: UInt16
        }
        func invitation() async throws -> Invitation {
            let deadline = ContinuousClock.now + .seconds(30)
            repeat {
                let (status, data) = try control.send(method: "GET", path: "/v1/start",
                                                      headers: [], body: Data())
                if status == 200 { return try JSONDecoder().decode(Invitation.self, from: data) }
                guard status == 202 else { throw SyncFailure.http }
                try await Task.sleep(for: .milliseconds(250))
            } while ContinuousClock.now < deadline
            throw SyncFailure.offline
        }
        let invite = try await invitation()
        let localURL = root.appendingPathComponent("Notebook.plist")
        let local = Library(url: localURL)
        var book = try await local.open()
        book.pages = [Page(id: "ferry", text: "Ferry\n5 × 6"), Page(id: "private_note", text: "Milk 14")]
        book.pages.append(Page(id: "local-quick-calculation", text: "4 + 3"))
        let offline = try await local.save(book)
        let file = try Data(contentsOf: localURL)
        let phone = ForegroundSync(store: store, loopback: invite.port)
        let pending = try await phone.request(code: invite.code, name: "Simulator")
        let waiting = try await phone.approved(pending.id)
        XCTAssertFalse(waiting)
        let match = try JSONDecoder().decode(PairingMatch.self, from: desktop("match"))
        XCTAssertTrue(pending.match.numbers == match.numbers && pending.match.words == match.words)
        try await expect(.waiting) {
            _ = try await phone.confirm(pending.id, matching: match, offline: offline, selected: [])
        }
        try desktop("approve")
        let approved = try await phone.approved(pending.id)
        XCTAssertTrue(approved)
        try await expect(.mismatch) {
            let wrong = PairingMatch(numbers: "wrong", words: match.words)
            _ = try await phone.confirm(pending.id, matching: wrong, offline: offline, selected: [])
        }
        try await expect(.invalid) {
            _ = try await phone.confirm(pending.id, matching: match, offline: offline,
                                        selected: ["local-quick-calculation"])
        }
        XCTAssertTrue(try store.read() == nil)
        let joined = try await phone.confirm(pending.id, matching: match, offline: offline,
                                             selected: ["ferry"])
        XCTAssertTrue(joined.pending)
        XCTAssertTrue(Set(joined.pages.map(\.id)) == ["trip", "map", "ferry"])
        let protected = try XCTUnwrap(store.read())
        XCTAssertNil(protected.range(of: Data("Ferry".utf8)))
        let checkpoint = try store.open(protected)
        XCTAssertNil(checkpoint.range(of: Data("private_note".utf8)))
        XCTAssertNil(checkpoint.range(of: Data("Milk 14".utf8)))
        XCTAssertNil(checkpoint.range(of: Data("local-quick-calculation".utf8)))
        XCTAssertNil(checkpoint.range(of: Data("4 + 3".utf8)))
        try await expect(.invalid) {
            _ = try await phone.save(joined.revision, edit: Page(id: "private_note", text: "Not shared"),
                                     position: nil)
        }
        _ = try await phone.exchange(joined.revision)
        try desktop("return")

        let position = SharedPosition(id: "trip", selection: NSRange(location: 7, length: 2), editing: true)
        let edit = Page(id: "trip", text: "Trip\ntrain 18")
        let previous = try XCTUnwrap(store.read())
        let writer = ForegroundSync(store: store, loopback: 0)
        let current = try await writer.open()
        let directory = store.directory.path
        let manager = FileManager.default
        let attributes = try manager.attributesOfItem(atPath: directory)
        let permissions = try XCTUnwrap(attributes[.posixPermissions])
        do {
            try manager.setAttributes([.posixPermissions: 0o500], ofItemAtPath: directory)
            defer { try? manager.setAttributes([.posixPermissions: permissions], ofItemAtPath: directory) }
            try await expect(.protection) {
                _ = try await writer.save(XCTUnwrap(current).revision, edit: edit, position: position)
            }
            XCTAssertTrue(try store.read() == previous)
        }
        let disconnected = ForegroundSync(store: store, loopback: 0)
        let before = try await disconnected.open()
        XCTAssertTrue(before?.pending == false)
        XCTAssertEqual(before?.pages.first { $0.id == "trip" }?.text, "Trip\ntrain 8")
        let edited = try await disconnected.save(XCTUnwrap(before).revision, edit: edit, position: position)
        try await expect(.offline) { _ = try await disconnected.exchange(edited.revision) }
        let restarted = ForegroundSync(store: store, loopback: invite.port)
        let restored = try await restarted.open()
        XCTAssertTrue(restored?.pending == true)
        XCTAssertEqual(restored?.position, position)
        XCTAssertTrue(restored?.pages.first { $0.id == "trip" }?.text == "Trip\ntrain 18")
        let beforeMove = try store.record(XCTUnwrap(store.read()))
        let moved = SharedPosition(id: "trip", selection: NSRange(location: 8, length: 0), editing: true)
        let located = try await restarted.save(XCTUnwrap(restored).revision, edit: nil, position: moved)
        let afterMove = try store.record(XCTUnwrap(store.read()))
        XCTAssertTrue(beforeMove.checkpoint == afterMove.checkpoint)
        XCTAssertEqual(afterMove.position, moved)
        let updated = try await restarted.exchange(located.revision)
        XCTAssertFalse(updated.pending)
        XCTAssertEqual(updated.position, moved)
        XCTAssertTrue(updated.pages.first { $0.id == "map" }?.text == "Map\nroute 7")
        try desktop("check")

        let draft = try await restarted.save(updated.revision, edit: Page(id: "trip", text: "Trip\ntrain 19"),
                                             position: position)
        let saved = try store.read()
        try await expect(.stale) {
            _ = try await restarted.save(updated.revision, edit: Page(id: "trip", text: "Older draft"),
                                         position: nil)
        }
        try await expect(.stale) { _ = try await disconnected.exchange(edited.revision) }
        try desktop("conflict")
        try await expect(.conflict) { _ = try await restarted.exchange(draft.revision) }
        try desktop("delete")
        try await expect(.review) { _ = try await restarted.exchange(draft.revision) }
        XCTAssertTrue(try store.read() == saved)
        let retained = try await restarted.open()
        XCTAssertTrue(retained?.pages.first { $0.id == "trip" }?.text == "Trip\ntrain 19")
        XCTAssertTrue(try Data(contentsOf: localURL) == file)
        try desktop("finish")
    }

    @MainActor
    func testLegacyAndRestoredAppearance() async throws {
        func capture(_ workspace: Workspace, _ name: String) async throws {
            await workspace.calculation?.value
            let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
            let window = UIWindow(windowScene: scene)
            let host = UIHostingController(rootView: NotebookView(workspace: workspace))
            window.rootViewController = host
            window.isHidden = false
            defer {
                window.isHidden = true
                window.rootViewController = nil
            }
            for style in [UIUserInterfaceStyle.light, .dark] {
                host.overrideUserInterfaceStyle = style
                host.view.layoutIfNeeded()
                try await Task.sleep(for: .milliseconds(200))
                let image = UIGraphicsImageRenderer(bounds: host.view.bounds).image { _ in
                    host.view.drawHierarchy(in: host.view.bounds, afterScreenUpdates: true)
                }
                let shot = XCTAttachment(image: image)
                shot.name = "opening-\(name)-" + (style == .light ? "light" : "dark")
                shot.lifetime = .keepAlways
                add(shot)
            }
        }
        let url = root.appendingPathComponent("Notebook.plist")
        let local = Library(url: url)
        var original = try await local.open()
        original.pages = [Page(id: "ferry", text: "Ferry\n5 × 6")]
        try await local.save(original)
        let peer = DelayedPeer()
        let first = Workspace(library: Library(url: url), client: peer)
        await first.open()
        try await capture(first, "legacy")
        first.select(0, shared: true)
        first.edit("Ferry\n5 × 6\n18 × 2", selection: NSRange(location: 18, length: 0))
        first.flush()
        await first.write?.value
        await first.shared.worker?.value
        let restored = Workspace(library: Library(url: url), client: peer)
        await restored.open()
        XCTAssertTrue(restored.sharing)
        try await capture(restored, "restored")
    }

    @MainActor
    func testOpenWaitsForProtectedPositionAndQuickReturnsToIt() async throws {
        let url = root.appendingPathComponent("Notebook.plist")
        let local = Library(url: url)
        var original = try await local.open()
        original.pages = [Page(id: "map", text: "Map\n5 × 6")]
        original.selection = NSRange(location: 3, length: 0)
        try await local.save(original)
        let peer = DelayedPeer()
        let first = Workspace(library: Library(url: url), client: peer)
        await first.open()
        first.select(1, shared: true)
        first.editing = true
        first.edit("Map\n18 × 23", selection: NSRange(location: 11, length: 0))
        first.flush()
        await first.write?.value
        await first.shared.worker?.value
        let selection = NSRange(location: 10, length: 1)
        first.move(selection)
        first.flush()
        await first.shared.worker?.value
        let offline = try await Library(url: url).open()
        XCTAssertEqual(offline.page.text, original.page.text)
        XCTAssertEqual(offline.selections, original.selections)

        await peer.pauseOpen()
        let next = Workspace(library: Library(url: url), client: peer)
        let opening = Task { await next.open() }
        try await peer.waitForExchange()
        XCTAssertTrue(next.state.pages.isEmpty)
        next.startQuickCalculation()
        await next.open()
        await peer.resumeOpen()
        await opening.value
        XCTAssertEqual(next.state.page.id, Page.quickID)
        XCTAssertTrue(next.hasReturn)
        next.edit("1 + 1", selection: NSRange(location: 5, length: 0))
        next.flush()
        await next.write?.value
        await next.shared.worker?.value
        let afterQuick = try await peer.open()
        XCTAssertEqual(afterQuick?.position?.selection, selection)
        next.returnToPage()
        XCTAssertTrue(next.sharing)
        XCTAssertEqual(next.state.selection, selection)
        XCTAssertEqual(next.state.page.text, "Map\n18 × 23")

        let last = Workspace(library: Library(url: url), client: peer)
        await last.open()
        XCTAssertTrue(last.sharing)
        XCTAssertTrue(last.editing)
        XCTAssertEqual(last.state.selection, selection)
        let pane = EditorPane(last)
        pane.display(last.state.page, answers: nil, copied: nil, quickEntry: 0)
        XCTAssertEqual(pane.editor.selectedRange, selection)
        let before = last.state.revision
        pane.editor.insertText("4")
        XCTAssertEqual(last.state.page.text, "Map\n18 × 24")
        await last.calculation?.value
        UIPasteboard.general.string = "unchanged"
        last.copy(last.line, revision: before)
        XCTAssertEqual(UIPasteboard.general.string, "unchanged")
        last.copy(last.line, revision: last.state.revision)
        XCTAssertEqual(UIPasteboard.general.string, "432")
        last.select(0)
        XCTAssertEqual(last.state.selection, original.selection)
        last.flush()
        await last.write?.value
        await last.shared.worker?.value
        let reopened = Workspace(library: Library(url: url), client: peer)
        await reopened.open()
        XCTAssertFalse(reopened.sharing)
        XCTAssertEqual(reopened.state.page.text, original.page.text)
        XCTAssertEqual(reopened.state.selection, original.selection)
        reopened.flush()
        await reopened.write?.value
    }

    @MainActor
    func testSelectionOnlyDuringExchangeSurvivesReorderAndSaveRetry() async throws {
        let url = root.appendingPathComponent("Notebook.plist")
        let peer = DelayedPeer()
        let first = Workspace(library: Library(url: url), client: peer)
        await first.open()
        first.shared.syncNow()
        try await peer.waitForExchange()
        first.select(1, shared: true)
        let caret = NSRange(location: 4, length: 0)
        first.move(caret)
        await peer.failSave()
        await peer.complete(reorder: true)
        await first.shared.worker?.value
        XCTAssertEqual(first.state.page.id, "map")
        XCTAssertEqual(first.state.selection, caret)
        XCTAssertEqual(first.shared.status, "Not saved")
        XCTAssertNil(first.shared.saved?.position)
        first.flush()
        await first.write?.value
        await first.shared.worker?.value
        XCTAssertFalse(first.shared.unsaved)
        XCTAssertTrue(first.shared.saved?.pending == false)
        let reopened = Workspace(library: Library(url: url), client: peer)
        await reopened.open()
        XCTAssertTrue(reopened.sharing)
        XCTAssertEqual(reopened.state.page.id, "map")
        XCTAssertEqual(reopened.state.index, 0)
        XCTAssertEqual(reopened.state.selection, caret)
    }

    @MainActor
    func testMissingOrLockedSharedPageRequiresAChoiceAndDamagedRangeCannotSplitUnicode() async throws {
        let url = root.appendingPathComponent("Notebook.plist")
        let peer = DelayedPeer()
        let first = Workspace(library: Library(url: url), client: peer)
        await first.open()
        first.select(1, shared: true)
        first.edit("🍊", selection: NSRange(location: 1, length: 0))
        first.flush()
        await first.write?.value
        await first.shared.worker?.value
        await peer.lock()
        let next = Workspace(library: Library(url: url), client: peer)
        await next.open()
        XCTAssertEqual(next.openFailure, .protectedCopy)
        XCTAssertTrue(next.state.pages.isEmpty)
        await next.open()
        XCTAssertTrue(next.sharing)
        XCTAssertEqual(next.state.page.id, "map")
        XCTAssertEqual(next.state.selection, NSRange(location: 2, length: 0))
        var revision = try XCTUnwrap(next.shared.saved?.revision)
        for range in [NSRange(location: 0, length: 1), NSRange(location: 2, length: Int.max)] {
            let position = SharedPosition(id: "map", selection: range, editing: false)
            revision = try await peer.save(revision, edit: nil, position: position).revision
            let reopened = Workspace(library: Library(url: url), client: peer)
            await reopened.open()
            XCTAssertEqual(reopened.state.selection, NSRange(location: 2, length: 0))
        }
        await peer.removeMap()
        let missing = Workspace(library: Library(url: url), client: peer)
        await missing.open()
        XCTAssertEqual(missing.openFailure, .missingPage)
        XCTAssertTrue(missing.state.pages.isEmpty)
        await missing.open(localOnly: true)
        XCTAssertFalse(missing.sharing)
        XCTAssertEqual(missing.state.page.id, first.local.page.id)
        missing.flush()
        await missing.write?.value
        await missing.shared.worker?.value
        let stored = try await peer.open()
        XCTAssertNil(stored?.position)
    }

    @MainActor
    func testNewerDraftSurvivesExchangeFailureAndStaleWriter() async throws {
        let client = DelayedPeer()
        let sync = SharedPages(client: client)
        await sync.open()
        sync.syncNow()
        try await client.waitForExchange()
        sync.book.pages[0].text = "Newer"
        sync.edited()
        await client.complete()
        await sync.worker?.value
        XCTAssertEqual(sync.book.page.text, "Newer")
        XCTAssertEqual(sync.saved?.pages.first?.text, "Newer")
        XCTAssertEqual(sync.status, "Pending")

        await client.failSave()
        sync.book.pages[0].text = "Later"
        sync.edited()
        sync.flush()
        await sync.worker?.value
        XCTAssertEqual(sync.status, "Not saved")
        XCTAssertEqual(sync.saved?.pages.first?.text, "Newer")
        sync.flush()
        await sync.worker?.value
        XCTAssertEqual(sync.saved?.pages.first?.text, "Later")

        sync.syncNow()
        try await client.waitForExchange()
        sync.book.pages[0].text = "Still typing"
        sync.edited()
        await client.complete(remote: "Changed elsewhere")
        await sync.worker?.value
        XCTAssertEqual(sync.failure, .stale)
        sync.syncNow()
        await sync.worker?.value
        XCTAssertEqual(sync.failure, .stale)
        XCTAssertEqual(sync.book.page.text, "Still typing")
        let stored = try await client.open()
        XCTAssertEqual(stored?.pages.first?.text, "Changed elsewhere")
    }

    @MainActor
    func testUnavailableCopyAndReviewDoNotStartOver() async throws {
        let peer = DelayedPeer()
        let sync = SharedPages(client: peer)
        await peer.lock()
        await sync.open()
        XCTAssertFalse(sync.ready)
        XCTAssertEqual(sync.failure, .protection)
        await sync.open()
        XCTAssertTrue(sync.ready)
        let revision = sync.saved?.revision
        for reason in [SyncFailure.conflict, .review] {
            sync.syncNow()
            try await peer.waitForExchange()
            await peer.stop(reason)
            await sync.worker?.value
            XCTAssertEqual(sync.failure, reason)
            XCTAssertTrue(sync.blocked)
            XCTAssertEqual(sync.saved?.revision, revision)
        }
        sync.leaveForeground()
        sync.syncNow()
        XCTAssertNil(sync.worker)
    }

    @MainActor
    func testSharedEditorAndLocalOriginalWithSameID() async throws {
        let url = root.appendingPathComponent("Notebook.plist")
        let local = Library(url: url)
        var original = try await local.open()
        original.pages = [Page(id: "ferry", text: "Ferry\n5 × 6"), Page(id: "park", text: "Park tickets")]
        original.selection = NSRange(location: 7, length: 0)
        try await local.save(original)
        let peer = DelayedPeer()
        let workspace = Workspace(library: Library(url: url), client: peer)
        await workspace.open()
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = try XCTUnwrap(scene.keyWindow)
        let presenter = try XCTUnwrap(window.rootViewController)
        let parent = UIViewController()
        parent.modalPresentationStyle = .overFullScreen
        let host = UIHostingController(rootView: NotebookView(workspace: workspace))
        parent.addChild(host)
        parent.view.addSubview(host.view)
        host.didMove(toParent: parent)
        presenter.present(parent, animated: false)
        defer {
            host.view.endEditing(true)
            parent.dismiss(animated: false)
        }
        func resize(_ width: CGFloat) async throws {
            host.view.transform = .identity
            host.view.frame = CGRect(x: 0, y: 0, width: width, height: 460)
            let scale = min(1, parent.view.bounds.width / width, parent.view.bounds.height / 460)
            host.view.transform = CGAffineTransform(scaleX: scale, y: scale)
            host.view.center = CGPoint(x: width * scale / 2, y: 230 * scale)
            host.view.layoutIfNeeded()
            try await Task.sleep(for: .milliseconds(150))
        }
        try await resize(320)
        workspace.select(0, shared: true)
        await workspace.calculation?.value
        try await resize(820)
        let editor = try XCTUnwrap(workspace.editor)
        XCTAssertTrue(presenter.presentedViewController === parent)
        XCTAssertTrue(editor.window === window && window.isKeyWindow)
        XCTAssertEqual(editor.text, "Ferry\n12 × 50")
        XCTAssertEqual(workspace.answers?.lines.last, "600")
        let old = workspace.state.revision
        editor.selectedRange = NSRange(location: editor.text.utf16.count, length: 0)
        editor.insertText("\n18 × 24")
        UIPasteboard.general.string = "previous"
        workspace.copy(1, revision: old)
        XCTAssertEqual(UIPasteboard.general.string, "previous")
        await workspace.calculation?.value
        workspace.copy(2, revision: workspace.state.revision)
        XCTAssertEqual(UIPasteboard.general.string, "432")
        let caret = editor.selectedRange
        workspace.flush()
        await workspace.shared.worker?.value
        await workspace.write?.value
        XCTAssertEqual(workspace.shared.status, "Pending")
        let reopened = try await Library(url: url).open()
        XCTAssertEqual(reopened.page.text, "Ferry\n5 × 6")
        XCTAssertEqual(reopened.selection, original.selection)
        for (name, width) in [("narrow", CGFloat(320)), ("wide", CGFloat(820))] {
            for style in [UIUserInterfaceStyle.light, .dark] {
                host.overrideUserInterfaceStyle = style
                try await resize(width)
                XCTAssertTrue(workspace.editor === editor)
                XCTAssertEqual(editor.selectedRange, caret)
                let image = UIGraphicsImageRenderer(bounds: host.view.bounds).image { _ in
                    host.view.drawHierarchy(in: host.view.bounds, afterScreenUpdates: true)
                }
                let shot = XCTAttachment(image: image)
                shot.name = "shared-\(name)-" + (style == .light ? "light" : "dark")
                shot.lifetime = .keepAlways
                add(shot)
            }
        }
        workspace.shared.syncNow()
        try await peer.waitForExchange()
        await peer.complete(remote: "Ferry\n15 × 5")
        await workspace.shared.worker?.value
        await workspace.calculation?.value
        try await resize(320)
        XCTAssertEqual(editor.text, "Ferry\n15 × 5")
        XCTAssertEqual(workspace.answers?.value(1, in: workspace.state), "75")
        let updatedCaret = NSRange(location: editor.text.utf16.count, length: 0)
        XCTAssertEqual(editor.selectedRange, updatedCaret)
        workspace.select(0)
        try await resize(320)
        XCTAssertEqual(editor.text, original.page.text)
        XCTAssertEqual(editor.selectedRange, original.selection)
        workspace.select(0, shared: true)
        try await resize(320)
        XCTAssertEqual(editor.selectedRange, updatedCaret)
        workspace.startQuickCalculation()
        XCTAssertFalse(workspace.sharing)
        XCTAssertEqual(workspace.state.page.id, Page.quickID)
        workspace.returnToPage()
        XCTAssertTrue(workspace.sharing)
        XCTAssertEqual(workspace.state.selection, updatedCaret)
        XCTAssertEqual(workspace.local.page.id, original.page.id)
        workspace.flush()
        await workspace.write?.value
        let afterQuick = try await Library(url: url).open()
        XCTAssertEqual(afterQuick.page.id, original.page.id)
        XCTAssertEqual(afterQuick.page.text, original.page.text)
    }
}

private actor DelayedPeer: SyncClient {
    private var snapshot = SharedNotebook(revision: UUID(), pages: [
        Page(id: "ferry", text: "Ferry\n12 × 50"), Page(id: "map", text: "Route")], pending: false)
    private var gate: CheckedContinuation<Void, Error>?
    private var fail = false
    private var locked = false
    private var paused = false

    func lock() { locked = true }
    func pauseOpen() { paused = true }
    func resumeOpen() {
        paused = false
        gate?.resume()
        gate = nil
    }
    func removeMap() {
        snapshot = SharedNotebook(revision: UUID(), pages: [snapshot.pages[0]], pending: snapshot.pending,
                                  position: snapshot.position)
    }
    func open() async throws -> SharedNotebook? {
        if paused { try await withCheckedThrowingContinuation { gate = $0 } }
        if locked { locked = false; throw SyncFailure.protection }
        return snapshot
    }
    func failSave() { fail = true }
    func save(_ revision: UUID, edit: Page?, position: SharedPosition?) throws -> SharedNotebook {
        if fail { fail = false; throw SyncFailure.protection }
        guard snapshot.revision == revision else { throw SyncFailure.stale }
        var pages = snapshot.pages
        if let edit {
            guard let index = pages.firstIndex(where: { $0.id == edit.id }) else { throw SyncFailure.stale }
            pages[index] = edit
        }
        snapshot = SharedNotebook(revision: UUID(), pages: pages, pending: edit != nil || snapshot.pending,
                                  position: position)
        return snapshot
    }

    func exchange(_ revision: UUID) async throws -> SharedNotebook {
        try await withCheckedThrowingContinuation { gate = $0 }
        return snapshot
    }

    func stop(_ reason: SyncFailure) {
        gate?.resume(throwing: reason)
        gate = nil
    }

    func waitForExchange() async throws {
        let limit = ContinuousClock.now + .seconds(10)
        while gate == nil {
            guard ContinuousClock.now < limit else { throw SyncFailure.waiting }
            await Task.yield()
        }
    }

    func complete(remote: String? = nil, reorder: Bool = false) {
        var pages = snapshot.pages
        if let remote { pages[0].text = remote }
        if reorder { pages.reverse() }
        snapshot = SharedNotebook(revision: UUID(), pages: pages, pending: false, position: snapshot.position)
        gate?.resume()
        gate = nil
    }

    func request(code: String, name: String) throws -> (id: UUID, match: PairingMatch) { throw SyncFailure.invalid }
    func approved(_ id: UUID) -> Bool { false }
    func cancel(_ id: UUID) {}
    func confirm(_ id: UUID, matching: PairingMatch, offline: Data, selected: [String]) throws -> SharedNotebook {
        throw SyncFailure.invalid
    }
    func saveConfirmation(_ id: UUID) throws -> SharedNotebook { throw SyncFailure.invalid }
}
