#if DEBUG && targetEnvironment(simulator)
import Foundation

actor SimulatorPeer: SyncClient {
    private let phone: ForegroundSync
    private let control: SyncRelay
    private var comparison: PairingMatch?

    @MainActor static func workspace() -> Workspace? {
        let env = ProcessInfo.processInfo.environment
        guard env["OMACUS_TEST_BOOK"] != nil else { return nil }
        guard let id = UUID(uuidString: env["OMACUS_TEST_BOOK"] ?? ""),
              let control = UInt16(env["OMACUS_TEST_CONTROL"] ?? ""),
              let relay = UInt16(env["OMACUS_TEST_RELAY"] ?? "") else { preconditionFailure() }
        let directory = URL.applicationSupportDirectory.appendingPathComponent(id.uuidString)
        let store = SyncStore(directory: directory.appendingPathComponent("Sync"), account: id.uuidString)
        return Workspace(library: Library(url: directory.appendingPathComponent("Notebook.plist")),
                         client: SimulatorPeer(store: store, relay: relay, control: control))
    }

    private init(store: SyncStore, relay: UInt16, control: UInt16) {
        phone = ForegroundSync(store: store, loopback: relay)
        self.control = SyncRelay(loopback: control)
    }

    func open() async throws -> SharedNotebook? { try await phone.open() }

    func request(code: String, name: String) async throws -> (id: UUID, match: PairingMatch) {
        struct Invitation: Decodable { let code: String }
        func read<T: Decodable>(_ path: String) throws -> T {
            let (status, data) = try control.send(method: "GET", path: path, headers: [], body: Data())
            guard status == 200 else { throw SyncFailure.http }
            return try JSONDecoder().decode(T.self, from: data)
        }
        let invite: Invitation = try read("/v1/start")
        let result = try await phone.request(code: invite.code, name: name)
        let desktop: PairingMatch = try read("/v1/match")
        guard desktop.numbers == result.match.numbers, desktop.words == result.match.words else {
            throw SyncFailure.mismatch
        }
        comparison = desktop
        return (result.id, PairingMatch(numbers: "000 000", words: "example only not real"))
    }

    func approved(_ id: UUID) async throws -> Bool { try await phone.approved(id) }
    func cancel(_ id: UUID) async { await phone.cancel(id) }

    func confirm(_ id: UUID, matching: PairingMatch, offline: Data,
                 selected: [String]) async throws -> SharedNotebook {
        guard let comparison else { throw SyncFailure.mismatch }
        return try await phone.confirm(id, matching: comparison, offline: offline, selected: selected)
    }

    func saveConfirmation(_ id: UUID) async throws -> SharedNotebook {
        try await phone.saveConfirmation(id)
    }

    func save(_ revision: UUID, edit: Page?, position: SharedPosition?) async throws -> SharedNotebook {
        try await phone.save(revision, edit: edit, position: position)
    }

    func exchange(_ revision: UUID) async throws -> SharedNotebook { try await phone.exchange(revision) }
}
#endif
