import Foundation
import Observation

@MainActor @Observable
final class SharedPages {
    let client: any SyncClient
    var book = Notebook(pages: [], index: 0)
    private(set) var ready = false
    private var opening = false
    private(set) var saved: SharedNotebook?
    private(set) var failure: SyncFailure?
    private(set) var exchanging = false
    private(set) var worker: Task<Void, Never>?
    private var dirty = Set<String>()
    private(set) var position: SharedPosition?
    private var wantsExchange = false
    private var network: Task<SharedNotebook, Error>?
    private var delay: Task<Void, Never>?
    var foreground = true
    @ObservationIgnored var pageChanged: (() -> Void)?

    init(client: any SyncClient) {
        self.client = client
    }

    var unsaved: Bool { !dirty.isEmpty || position != saved?.position }
    var blocked: Bool {
        failure == .stale || failure == .review || failure == .conflict || failure == .protection
    }
    var status: String {
        if failure == .stale { return unsaved ? "Not saved" : "Copy changed" }
        if unsaved { return failure == nil || failure == .offline ? "Saving…" : "Not saved" }
        if exchanging { return "Syncing…" }
        if failure == .offline { return "Offline" }
        if failure != nil { return "Sync paused" }
        if saved?.pending == true { return "Pending" }
        return exchanged ? "Exchanged" : "Saved here"
    }

    private var exchanged = false
    var detail: String {
        switch failure {
        case .stale:
            return unsaved ? "The saved copy changed. Copy your unsaved text before closing Omacus."
                : "The saved copy changed. Check it again before editing."
        case .review, .conflict:
            return "Sync stopped. A page may be locked, deleted or edited on both devices. Check the other device. No drafts were replaced."
        case .offline:
            return "Couldn’t reach Sync. Try again when connected."
        case .http:
            return "Sync couldn’t complete the exchange. Check the other device and try again."
        case .some:
            return unsaved ? "Couldn’t save your edits. Unlock this device and retry before closing Omacus."
                : "Couldn’t open or update the protected copy. Unlock this device and retry."
        case nil:
            if unsaved { return "Saving edits on this device…" }
            if saved?.pending == true { return "Saved here. Changes are waiting for Sync." }
            if exchanged { return "Exchanged with the server. Other devices may not have read these changes yet." }
            return "Saved here. Sync now to check for changes."
        }
    }

    func open() async {
        guard !ready, saved == nil, !opening else { return }
        opening = true
        defer { opening = false }
        do {
            if let result = try await client.open() { install(result) }
            failure = nil
            ready = true
        } catch {
            failure = .protection
        }
    }

    func joined(_ result: SharedNotebook) {
        install(result)
        if !Task.isCancelled { syncNow() }
    }

    private func install(_ result: SharedNotebook) {
        let previous = book.pages.isEmpty ? nil : book.page
        if saved == nil { position = result.position }
        saved = result
        let drafts = book.pages.filter { dirty.contains($0.id) }
        book.pages = result.pages.map { incoming in
            drafts.first { $0.id == incoming.id } ?? incoming
        }
        book.index = result.pages.firstIndex { $0.id == (previous?.id ?? position?.id) } ?? 0
        if previous == nil, let position, !book.pages.isEmpty, book.page.id == position.id {
            book.selection = position.selection
        }
        for page in book.pages {
            guard let range = book.selections[page.id] else { continue }
            let text = page.text as NSString
            func boundary(_ offset: Int) -> Bool {
                if offset == text.length { return true }
                guard offset >= 0, offset < text.length,
                      !UTF16.isTrailSurrogate(text.character(at: offset)) else { return false }
                return text.rangeOfComposedCharacterSequence(at: offset).location == offset
            }
            if !boundary(range.location) || range.length < 0 || range.length > text.length - range.location
                || !boundary(NSMaxRange(range)) {
                book.selections[page.id] = NSRange(location: text.length, length: 0)
            }
        }
        guard let previous, !book.pages.isEmpty,
              !previous.text.utf8.elementsEqual(book.page.text.utf8) else { return }
        pageChanged?()
    }

    func remember(_ next: SharedPosition?) {
        guard saved != nil, next != position else { return }
        position = next
        if !blocked || (dirty.isEmpty && failure != .stale) { schedule(delayed: next != nil) }
    }

    func edited() {
        dirty.insert(book.page.id)
        network?.cancel()
        if !blocked { schedule(delayed: true) }
    }

    func leaveForeground() {
        foreground = false
        wantsExchange = false
        network?.cancel()
        flush()
    }

    func flush() {
        guard unsaved, !blocked || failure == .protection else { return }
        schedule(delayed: false)
    }

    func syncNow() {
        guard foreground, saved != nil, !exchanging else { return }
        wantsExchange = true
        schedule(delayed: false)
    }

    private func schedule(delayed: Bool) {
        if !delayed { delay?.cancel() }
        guard worker == nil else { return }
        if delayed {
            delay = Task { try? await Task.sleep(for: .milliseconds(200)) }
        }
        worker = Task(priority: .medium) {
            await delay?.value
            delay = nil
            await drain()
            worker = nil
        }
    }

    private func drain() async {
        do {
            if failure == .stale {
                guard let latest = try? await client.open(), let saved,
                      canApply(latest, over: saved) else { throw SyncFailure.stale }
                install(latest)
            }
            while let snapshot = saved {
                if unsaved {
                    let id = position.flatMap { dirty.contains($0.id) ? $0.id : nil } ?? dirty.first
                    let page = book.pages.first { $0.id == id }
                    guard page?.id == id else { throw SyncFailure.stale }
                    saved = try await client.save(snapshot.revision, edit: page, position: position)
                    if let page {
                        failure = nil
                        exchanged = false
                        if book.pages.first(where: { $0.id == page.id })?.text.utf8.elementsEqual(page.text.utf8) == true {
                            dirty.remove(page.id)
                        }
                    } else if failure == .protection {
                        failure = nil
                    }
                } else if wantsExchange && foreground {
                    wantsExchange = false
                    exchanging = true
                    defer {
                        exchanging = false
                        network = nil
                    }
                    let request = Task { try await client.exchange(snapshot.revision) }
                    network = request
                    do {
                        let result = try await request.value
                        guard canApply(result, over: snapshot) else { throw SyncFailure.stale }
                        install(result)
                        failure = nil
                        exchanged = true
                    } catch {
                        if !request.isCancelled || error as? SyncFailure == .stale { throw error }
                    }
                } else {
                    break
                }
            }
        } catch {
            wantsExchange = false
            failure = error as? SyncFailure ?? .protection
        }
    }

    private func canApply(_ result: SharedNotebook, over previous: SharedNotebook) -> Bool {
        let ids = Set(result.pages.map(\.id))
        guard previous.pages.allSatisfy({ ids.contains($0.id) }) else { return false }
        return dirty.allSatisfy { id in
            guard let old = previous.pages.first(where: { $0.id == id }),
                  let new = result.pages.first(where: { $0.id == id }) else { return false }
            return old.text.utf8.elementsEqual(new.text.utf8)
        }
    }
}
