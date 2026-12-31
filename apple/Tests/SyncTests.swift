import Security
import SwiftUI
import XCTest
@testable import Omacus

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
        let invite = try JSONDecoder().decode(Invitation.self, from: desktop("start"))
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
            _ = try await phone.edit(joined.revision, id: "private_note", text: "Not shared")
        }
        _ = try await phone.exchange(joined.revision)
        try desktop("return")

        let disconnected = ForegroundSync(store: store, loopback: 0)
        let before = try await disconnected.open()
        let edited = try await disconnected.edit(XCTUnwrap(before).revision, id: "trip",
                                                 text: "Trip\ntrain 18")
        try await expect(.offline) { _ = try await disconnected.exchange(edited.revision) }
        let restarted = ForegroundSync(store: store, loopback: invite.port)
        let restored = try await restarted.open()
        XCTAssertTrue(restored?.pending == true)
        XCTAssertTrue(restored?.pages.first { $0.id == "trip" }?.text == "Trip\ntrain 18")
        let updated = try await restarted.exchange(XCTUnwrap(restored).revision)
        XCTAssertFalse(updated.pending)
        XCTAssertTrue(updated.pages.first { $0.id == "map" }?.text == "Map\nroute 7")
        try desktop("check")

        let draft = try await restarted.edit(updated.revision, id: "trip", text: "Trip\ntrain 19")
        let saved = try store.read()
        try await expect(.stale) {
            _ = try await restarted.edit(updated.revision, id: "trip", text: "Older draft")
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

    func lock() { locked = true }
    func open() throws -> SharedNotebook? {
        if locked { locked = false; throw SyncFailure.protection }
        return snapshot
    }
    func failSave() { fail = true }
    func edit(_ revision: UUID, id: String, text: String) throws -> SharedNotebook {
        if fail { fail = false; throw SyncFailure.protection }
        guard snapshot.revision == revision else { throw SyncFailure.stale }
        var pages = snapshot.pages
        pages[0].text = text
        snapshot = SharedNotebook(revision: UUID(), pages: pages, pending: true)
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

    func complete(remote: String? = nil) {
        var pages = snapshot.pages
        if let remote { pages[0].text = remote }
        snapshot = SharedNotebook(revision: UUID(), pages: pages, pending: false)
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
