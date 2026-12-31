import Foundation

struct Page: Decodable, Identifiable {
    static let quickID = "local-quick-calculation"
    let id: String
    var text: String

    init(id: String = UUID().uuidString, text: String = "") {
        self.id = id
        self.text = text
    }

    var title: String {
        if id == Self.quickID { return "Quick calculation" }
        let first = text.prefix { !$0.isNewline }.trimmingCharacters(in: .whitespaces)
        return first.isEmpty ? "Untitled" : first
    }
}

struct Notebook {
    var pages: [Page]
    var index: Int
    var selections: [String: NSRange] = [:]
    var revision: UInt64 = 0
    var returnID: String?

    var page: Page { pages[index] }
    var selection: NSRange {
        get { selections[page.id] ?? NSRange(location: 0, length: 0) }
        set { selections[page.id] = newValue }
    }
}

struct Answers: Decodable {
    let id: String
    let revision: UInt64
    let lines: [String?]

    func value(_ line: Int, in notebook: Notebook) -> String? {
        guard revision == notebook.revision, id == notebook.page.id, lines.indices.contains(line) else {
            return nil
        }
        return lines[line]
    }
}

private enum BookError: Error {
    case invalid, bridge(Int32)
}

func borrowed<T>(_ data: Data, _ call: (OmacusBytes) throws -> T) rethrows -> T {
    try data.withUnsafeBytes {
        try call(OmacusBytes(data: $0.bindMemory(to: UInt8.self).baseAddress, len: $0.count))
    }
}

private func check(_ status: Int32) throws {
    guard status == OMACUS_OK else { throw BookError.bridge(status) }
}

private func take(_ reply: OmacusReply) throws -> Data {
    defer { omacus_free_reply(reply) }
    try check(reply.status)
    guard let start = reply.bytes.data, reply.bytes.len > 0 else { throw BookError.invalid }
    return Data(bytes: start, count: reply.bytes.len)
}

private final class Book {
    let pointer: OpaquePointer
    var texts: [String: String] = [:]
    var encoded: Data?

    init(_ bytes: Data?) throws {
        var handle: OpaquePointer?
        if let bytes {
            try borrowed(bytes) { try check(omacus_load($0, &handle)) }
        } else {
            try check(omacus_new(&handle))
        }
        guard let handle else { throw BookError.invalid }
        pointer = handle
        encoded = bytes
    }

    deinit { omacus_close(pointer) }

    func snapshot() throws -> [Page] {
        struct Snapshot: Decodable { let pages: [Page] }
        let data = try take(omacus_snapshot(pointer))
        let pages = try JSONDecoder().decode(Snapshot.self, from: data).pages
        for page in pages {
            guard texts[page.id] == nil else { throw BookError.invalid }
            texts[page.id] = page.text
        }
        return pages
    }

    func apply(_ pages: [Page]) throws {
        for page in pages where texts[page.id]?.utf8.elementsEqual(page.text.utf8) != true {
            try borrowed(Data(page.id.utf8)) { id in
                if texts[page.id] == nil { try check(omacus_add(pointer, id)) }
                try borrowed(Data(page.text.utf8)) { try check(omacus_edit(pointer, id, $0)) }
            }
            texts[page.id] = page.text
            encoded = nil
        }
    }
}

actor Library {
    #if canImport(Darwin)
    private let queue = DispatchSerialQueue(label: "com.omacus.notebook", qos: .userInitiated)
    nonisolated var unownedExecutor: UnownedSerialExecutor { queue.asUnownedSerialExecutor() }
    #endif

    private struct Envelope: Codable {
        let book: Data
        let active: String
        let selections: [String: NSRange]
    }

    private let url: URL
    private var book: Book?
    private var sharedCalculator: Book?
    private var committed: Data?
    private var opened = false
    private var revision: UInt64 = 0

    init(url: URL = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("Notebook.plist")) {
        self.url = url
    }

    func open() throws -> Notebook {
        let envelope: Envelope
        do {
            envelope = try PropertyListDecoder().decode(Envelope.self, from: Data(contentsOf: url))
        } catch CocoaError.fileReadNoSuchFile {
            book = try Book(nil)
            opened = true
            return Notebook(pages: [Page()], index: 0)
        }
        let loaded = try Book(envelope.book)
        let pages = try loaded.snapshot()
        guard let index = pages.firstIndex(where: { $0.id == envelope.active }) else {
            throw BookError.invalid
        }
        book = loaded
        committed = envelope.book
        opened = true
        return Notebook(pages: pages, index: index, selections: envelope.selections)
    }

    private func withBook<T>(_ state: Notebook, _ call: (Book) throws -> T) throws -> T {
        try Task.checkCancellation()
        guard opened, state.revision >= revision else { throw CancellationError() }
        revision = state.revision
        if book == nil {
            let restored = try Book(committed)
            _ = try restored.snapshot()
            book = restored
        }
        guard let book else { throw BookError.invalid }
        do {
            try book.apply(state.pages)
            return try call(book)
        } catch {
            self.book = nil
            throw error
        }
    }

    func calculate(_ state: Notebook) throws -> Answers {
        try withBook(state) { try answers(state, in: $0) }
    }

    func calculateShared(_ state: Notebook) throws -> Answers {
        try Task.checkCancellation()
        let scratch = try sharedCalculator ?? Book(nil)
        sharedCalculator = nil
        try scratch.apply([state.page])
        let result = try answers(state, in: scratch)
        sharedCalculator = scratch
        return result
    }

    private func answers(_ state: Notebook, in book: Book) throws -> Answers {
        let data = try borrowed(Data(state.page.id.utf8)) {
            try take(omacus_answers(book.pointer, $0, state.revision))
        }
        let result = try JSONDecoder().decode(Answers.self, from: data)
        guard result.id == state.page.id, result.revision == state.revision,
              result.lines.count == state.page.text.utf8.filter({ $0 == 10 }).count + 1
        else { throw BookError.invalid }
        return result
    }

    @discardableResult
    func save(_ state: Notebook) throws -> Data {
        let bytes = try withBook(state) { book in
            if let bytes = book.encoded { return bytes }
            let bytes = try take(omacus_save(book.pointer))
            book.encoded = bytes
            return bytes
        }
        let envelope = Envelope(book: bytes, active: state.returnID ?? state.page.id,
                                selections: state.selections)
        let data = try PropertyListEncoder().encode(envelope)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(),
                                                withIntermediateDirectories: true)
        try data.write(to: url, options: [.atomic, .completeFileProtection])
        committed = bytes
        return bytes
    }
}
