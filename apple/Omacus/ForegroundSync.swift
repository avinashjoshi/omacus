import Foundation

enum SyncFailure: Error, Equatable {
    case invalid, offline, waiting, mismatch, rejected, stale, conflict, review, http, protection
}

struct PairingMatch: Decodable {
    let numbers: String
    let words: String
}

struct SharedNotebook {
    let revision: UUID
    let pages: [Page]
    let pending: Bool
    var position: SharedPosition?
}

protocol SyncClient: Actor {
    func open() async throws -> SharedNotebook?
    func request(code: String, name: String) async throws -> (id: UUID, match: PairingMatch)
    func approved(_ id: UUID) async throws -> Bool
    func cancel(_ id: UUID) async
    func confirm(_ id: UUID, matching: PairingMatch, offline: Data,
                 selected: [String]) async throws -> SharedNotebook
    func saveConfirmation(_ id: UUID) async throws -> SharedNotebook
    func save(_ revision: UUID, edit: Page?, position: SharedPosition?) async throws -> SharedNotebook
    func exchange(_ revision: UUID) async throws -> SharedNotebook
}

private func checkSync(_ status: Int32) throws {
    switch Int(status) {
    case OMACUS_OK: return
    case OMACUS_OFFLINE: throw SyncFailure.offline
    case OMACUS_WAITING: throw SyncFailure.waiting
    case OMACUS_MISMATCH: throw SyncFailure.mismatch
    case OMACUS_REJECTED: throw SyncFailure.rejected
    case OMACUS_STALE: throw SyncFailure.stale
    case OMACUS_CONFLICT: throw SyncFailure.conflict
    case OMACUS_REVIEW: throw SyncFailure.review
    case OMACUS_HTTP: throw SyncFailure.http
    default: throw SyncFailure.invalid
    }
}

private func readSync<T>(_ reply: OmacusReply, _ read: (Data) throws -> T) throws -> T {
    defer { omacus_free_reply(reply) }
    try checkSync(reply.status)
    guard let data = reply.bytes.data, reply.bytes.len > 0 else { throw SyncFailure.invalid }
    return try read(Data(bytesNoCopy: UnsafeMutableRawPointer(mutating: data),
                         count: reply.bytes.len, deallocator: .none))
}

private final class Call {
    let relay: SyncRelay
    var response: NSData?

    init(_ relay: SyncRelay) { self.relay = relay }

    func run<T>(_ operation: (OmacusRelay) throws -> T) rethrows -> T {
        try withExtendedLifetime(self) {
            try operation(OmacusRelay(context: Unmanaged.passUnretained(self).toOpaque()) {
                context, method, path, headers, body, output in
                guard let context, let output, !Task.isCancelled else { return 0 }
                let call = Unmanaged<Call>.fromOpaque(context).takeUnretainedValue()
                func copy(_ bytes: OmacusBytes) -> Data {
                    bytes.len == 0 ? Data() : Data(bytes: bytes.data, count: bytes.len)
                }
                do {
                    let (status, data) = try call.relay.send(
                        method: String(decoding: copy(method), as: UTF8.self),
                        path: String(decoding: copy(path), as: UTF8.self),
                        headers: JSONDecoder().decode([[String]].self, from: copy(headers)),
                        body: copy(body))
                    let bytes = data as NSData
                    call.response = bytes
                    output.pointee = OmacusBytes(data: bytes.bytes.assumingMemoryBound(to: UInt8.self),
                                                 len: bytes.length)
                    return status
                } catch {
                    return 0
                }
            })
        }
    }
}

private final class Pairing {
    let pointer: OpaquePointer
    let id = UUID()
    init(_ pointer: OpaquePointer) { self.pointer = pointer }
    deinit { omacus_pair_close(pointer) }
}

private final class Session {
    let pointer: OpaquePointer
    init(_ pointer: OpaquePointer) { self.pointer = pointer }
    deinit { omacus_sync_close(pointer) }

    func snapshot() throws -> SharedNotebook {
        struct Snapshot: Decodable {
            let pages: [Page]
            let pending: Bool
        }
        return try readSync(omacus_sync_snapshot(pointer)) {
            let view = try JSONDecoder().decode(Snapshot.self, from: $0)
            return SharedNotebook(revision: UUID(), pages: view.pages, pending: view.pending)
        }
    }
}

actor ForegroundSync: SyncClient {
    static let shared = ForegroundSync()
    private let queue = DispatchSerialQueue(label: "com.omacus.sync", qos: .default)
    nonisolated var unownedExecutor: UnownedSerialExecutor { queue.asUnownedSerialExecutor() }

    private let store: SyncStore
    private let relay: SyncRelay
    private var pairing: Pairing?
    private var unsaved: Session?
    private var current: SharedNotebook?
    private var sealed: Data?

    private init() {
        store = SyncStore()
        relay = SyncRelay()
    }

    #if DEBUG && targetEnvironment(simulator)
    init(store: SyncStore, loopback port: UInt16) {
        self.store = store
        relay = SyncRelay(loopback: port)
    }
    #endif

    func request(code: String, name: String) throws -> (id: UUID, match: PairingMatch) {
        try Task.checkCancellation()
        guard pairing == nil, sealed == nil, try store.read() == nil else { throw SyncFailure.stale }
        var pointer: OpaquePointer?
        try Call(relay).run { relay in
            try borrowed(Data(code.utf8)) { code in
                try borrowed(Data(name.utf8)) { try checkSync(omacus_pair(relay, code, $0, &pointer)) }
            }
        }
        guard let pointer else { throw SyncFailure.invalid }
        let pair = Pairing(pointer)
        let match = try readSync(omacus_pair_match(pointer)) {
            try JSONDecoder().decode(PairingMatch.self, from: $0)
        }
        try Task.checkCancellation()
        pairing = pair
        return (pair.id, match)
    }

    func cancel(_ id: UUID) {
        guard pairing?.id == id else { return }
        pairing = nil
        unsaved = nil
    }

    func approved(_ id: UUID) throws -> Bool {
        try Task.checkCancellation()
        guard let pairing, pairing.id == id, unsaved == nil else { throw SyncFailure.stale }
        let status = Call(relay).run { omacus_pair_poll(pairing.pointer, $0) }
        if status == OMACUS_WAITING { return false }
        try checkSync(status)
        return true
    }

    func confirm(_ id: UUID, matching match: PairingMatch, offline: Data,
                 selected: [String]) throws -> SharedNotebook {
        try Task.checkCancellation()
        guard !selected.contains("local-quick-calculation") else { throw SyncFailure.invalid }
        guard let pairing, pairing.id == id, unsaved == nil, try store.read() == nil else {
            throw SyncFailure.stale
        }
        var pointer: OpaquePointer?
        let ids = try JSONEncoder().encode(selected)
        let status = Call(relay).run { relay in
            borrowed(Data(match.numbers.utf8)) { numbers in
                borrowed(Data(match.words.utf8)) { words in
                    borrowed(offline) { book in
                        borrowed(ids) {
                            omacus_pair_confirm(pairing.pointer, relay, numbers, words, book, $0, &pointer)
                        }
                    }
                }
            }
        }
        if status == OMACUS_INTERNAL { cancel(id) }
        try checkSync(status)
        guard let pointer else { throw SyncFailure.invalid }
        unsaved = Session(pointer)
        try Task.checkCancellation()
        return try saveConfirmation(id)
    }

    func saveConfirmation(_ id: UUID) throws -> SharedNotebook {
        guard pairing?.id == id, let unsaved else { throw SyncFailure.stale }
        let result = try commit(unsaved, replacing: nil)
        cancel(id)
        return result
    }

    private func restore(_ bytes: Data) throws -> (Session, SharedPosition?) {
        var record = try store.record(bytes)
        defer { record.checkpoint.resetBytes(in: 0..<record.checkpoint.count) }
        var pointer: OpaquePointer?
        try borrowed(record.checkpoint) { try checkSync(omacus_sync_open($0, &pointer)) }
        guard let pointer else { throw SyncFailure.invalid }
        return (Session(pointer), record.position)
    }

    func open() throws -> SharedNotebook? {
        try Task.checkCancellation()
        guard let bytes = try store.read() else {
            if sealed != nil { throw SyncFailure.protection }
            return nil
        }
        let (session, position) = try restore(bytes)
        var view = try session.snapshot()
        view.position = position
        return installed(bytes, view)
    }

    private func installed(_ bytes: Data, _ view: SharedNotebook) -> SharedNotebook {
        current = view
        sealed = bytes
        return view
    }

    private func commit(_ session: Session, position: SharedPosition? = nil,
                        replacing previous: Data?) throws -> SharedNotebook {
        var view = try session.snapshot()
        view.position = position
        let bytes = try readSync(omacus_sync_checkpoint(session.pointer)) {
            try store.save($0, position: position, replacing: previous)
        }
        return installed(bytes, view)
    }

    private func update(_ expected: UUID, position: SharedPosition?,
                        _ work: (OpaquePointer) throws -> Void) throws -> SharedNotebook {
        try Task.checkCancellation()
        guard expected == current?.revision, let sealed, try store.read() == sealed else { throw SyncFailure.stale }
        let (session, _) = try restore(sealed)
        try work(session.pointer)
        try Task.checkCancellation()
        return try commit(session, position: position, replacing: sealed)
    }

    func save(_ revision: UUID, edit: Page?, position: SharedPosition?) throws -> SharedNotebook {
        guard let edit else {
            try Task.checkCancellation()
            guard let current, revision == current.revision, let sealed else { throw SyncFailure.stale }
            var record = try store.record(sealed)
            defer { record.checkpoint.resetBytes(in: 0..<record.checkpoint.count) }
            let bytes = try store.save(record.checkpoint, position: position, replacing: sealed)
            return installed(bytes, SharedNotebook(revision: UUID(), pages: current.pages,
                                                   pending: current.pending, position: position))
        }
        return try update(revision, position: position) { session in
            try borrowed(Data(edit.id.utf8)) { id in
                try borrowed(Data(edit.text.utf8)) { try checkSync(omacus_sync_edit(session, id, $0)) }
            }
        }
    }

    func exchange(_ revision: UUID) throws -> SharedNotebook {
        try update(revision, position: current?.position) { session in
            try Call(relay).run { try checkSync(omacus_sync_exchange(session, $0)) }
        }
    }
}
