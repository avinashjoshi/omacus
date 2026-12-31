import Security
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
        XCTAssertTrue(Set(joined.pages.map(\.id)) == ["trip", "map", "ferry"])
        let protected = try XCTUnwrap(store.read())
        XCTAssertNil(protected.range(of: Data("Ferry".utf8)))
        let checkpoint = try store.open(protected)
        XCTAssertNil(checkpoint.range(of: Data("private_note".utf8)))
        XCTAssertNil(checkpoint.range(of: Data("Milk 14".utf8)))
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
        XCTAssertTrue(restored?.pages.first { $0.id == "trip" }?.text == "Trip\ntrain 18")
        let updated = try await restarted.exchange(XCTUnwrap(restored).revision)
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
}
