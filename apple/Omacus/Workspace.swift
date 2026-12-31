import SwiftUI
import UIKit

@MainActor @Observable
final class Workspace {
    enum OpenFailure { case local, protectedCopy, missingPage }

    private let library: Library
    let shared: SharedPages
    private(set) var local = Notebook(pages: [], index: 0)
    private(set) var sharing = false
    private var revision: UInt64 = 0
    private var returnToShared = false
    private(set) var state: Notebook {
        get { sharing ? shared.book : local }
        set {
            if sharing { shared.book = newValue }
            else { local = newValue }
        }
    }
    var hasReturn: Bool { returnToShared || state.returnID != nil }
    var showingSync = false
    private var pendingSync = false
    private(set) var replacement = 0
    private(set) var answers: Answers?
    private(set) var openFailure: OpenFailure?
    private var opening = false
    private(set) var saveFailed = false
    private(set) var calculationFailed = false
    private(set) var copied: Int?
    private(set) var calculation: Task<Void, Never>?
    private(set) var write: Task<Void, Never>?
    private var feedback: Task<Void, Never>?
    private var change = 0
    private var saved = 0
    private var backgroundTask = UIBackgroundTaskIdentifier.invalid
    private var pendingQuick = false
    private(set) var quickEntry = 0
    var showingPages = false
    var editing = false
    var regions = Regions()
    @ObservationIgnored weak var editor: PageEditor?

    init(library: Library = Library(), client: any SyncClient = ForegroundSync.shared) {
        self.library = library
        shared = SharedPages(client: client)
        shared.pageChanged = { [weak self] in
            guard let self, sharing else { return }
            replacement += 1
            changed()
        }
    }

    var line: Int {
        state.page.text.utf16.prefix(state.selection.location).reduce(0) { $1 == 10 ? $0 + 1 : $0 }
    }

    func open(localOnly: Bool = false) async {
        guard !opening, state.pages.isEmpty else { return }
        opening = true
        defer { opening = false }
        openFailure = nil
        do {
            let notebook = try await library.open()
            if !localOnly {
                await shared.open()
                guard shared.ready else {
                    openFailure = .protectedCopy
                    return
                }
                if let position = shared.position {
                    guard !shared.book.pages.isEmpty, shared.book.page.id == position.id else {
                        openFailure = .missingPage
                        return
                    }
                    sharing = true
                    editing = position.editing
                }
            }
            local = notebook
            #if DEBUG && targetEnvironment(simulator)
            if shared.client is SimulatorPeer, local.pages.count == 1, local.page.text.isEmpty {
                local.pages = [Page(id: "ferry", text: "Ferry\n5 × 6"),
                               Page(id: "private_note", text: "Ferry\nPersonal fares"),
                               Page(id: Page.quickID, text: "4 + 3")]
            }
            #endif
            if pendingQuick { startQuickCalculation() }
            else { changed() }
        } catch {
            openFailure = .local
        }
    }

    func select(_ index: Int, shared isShared: Bool = false) {
        editor?.unmarkText()
        guard index != state.index || sharing != isShared else { return }
        guard (isShared ? shared.book : local).pages.indices.contains(index) else { return }
        returnToShared = false
        if isShared, let id = local.returnID,
           let previous = local.pages.firstIndex(where: { $0.id == id }) {
            local.index = previous
        }
        local.returnID = nil
        sharing = isShared
        state.index = index
        if sharing { rememberSharedPosition() }
        changed()
    }

    func startQuickCalculation() {
        pendingQuick = state.pages.isEmpty || showingPages || showingSync
        if pendingQuick {
            if showingSync { showingSync = false; return }
            showingPages = false
            return
        }
        editor?.unmarkText()
        if sharing {
            returnToShared = true
            sharing = false
        }
        if state.page.id != Page.quickID {
            state.returnID = state.page.id
            if let index = state.pages.firstIndex(where: { $0.id == Page.quickID }) {
                state.index = index
            } else {
                state.pages.append(Page(id: Page.quickID))
                state.index = state.pages.count - 1
            }
        }
        if !state.page.text.isEmpty, state.page.text.utf8.last != 10 {
            state.pages[state.index].text.append("\n")
        }
        state.selection = NSRange(location: state.page.text.utf16.count, length: 0)
        quickEntry += 1
        editing = true
        changed()
    }

    func focusEditorIfNeeded() {
        guard editing, let editor, editor.isEditable, !editor.isFirstResponder else { return }
        if !sharing, state.page.id == Page.quickID {
            guard let window = editor.window, window.isKeyWindow,
                  window.windowScene?.activationState == .foregroundActive else { return }
        }
        editor.becomeFirstResponder()
    }

    func pagesDismissed() {
        if pendingQuick { startQuickCalculation() }
        else if pendingSync { showingSync = true }
        pendingSync = false
    }

    func showSync() {
        editor?.resignFirstResponder()
        if showingPages {
            pendingSync = true
            showingPages = false
        } else {
            showingSync = true
        }
    }

    func returnToPage() {
        if returnToShared {
            select(shared.book.index, shared: true)
            editing = true
            return
        }
        guard let id = state.returnID,
              let index = state.pages.firstIndex(where: { $0.id == id }) else { return }
        select(index)
        editing = true
    }

    func addPage() {
        editor?.unmarkText()
        local.pages.append(Page())
        select(local.pages.count - 1)
        editing = true
    }

    func edit(_ text: String, selection: NSRange) {
        state.pages[state.index].text = text
        state.selection = selection
        if sharing {
            shared.edited()
            rememberSharedPosition()
        }
        changed()
    }

    func move(_ range: NSRange) {
        guard range.location != NSNotFound, state.selection != range else { return }
        state.selection = range
        if sharing { rememberSharedPosition() }
        else { scheduleWrite() }
    }

    private func rememberSharedPosition() {
        shared.remember(SharedPosition(id: state.page.id, selection: state.selection, editing: editing))
    }

    private func changed() {
        revision += 1
        state.revision = revision
        answers = nil
        copied = nil
        recalculate()
        if !sharing { scheduleWrite() }
    }

    func recalculate() {
        calculation?.cancel()
        calculationFailed = false
        calculation = Task(priority: .medium) { [state, sharing] in
            do {
                let result = try await sharing ? library.calculateShared(state) : library.calculate(state)
                guard !Task.isCancelled, state.revision == self.state.revision else { return }
                answers = result
            } catch {
                if !Task.isCancelled { calculationFailed = true }
            }
        }
    }

    func copy(_ line: Int, revision: UInt64) {
        guard revision == state.revision,
              let value = answers?.value(line, in: state),
              editor?.markedTextRange == nil else { return }
        UIPasteboard.general.string = value
        UIAccessibility.post(notification: .announcement, argument: "Copied \(value)")
        copied = line
        feedback?.cancel()
        feedback = Task {
            try? await Task.sleep(for: .seconds(1.5))
            if !Task.isCancelled { copied = nil }
        }
    }

    private func scheduleWrite() {
        change += 1
        guard write == nil else { return }
        write = Task(priority: .medium) {
            try? await Task.sleep(for: .milliseconds(200))
            if !Task.isCancelled { await persist() }
        }
    }

    private func persist() async {
        repeat {
            let version = change
            do {
                try await library.save(local)
                guard !Task.isCancelled else { return }
                saved = version
                saveFailed = false
                if version == change, !sharing, !returnToShared { shared.remember(nil) }
            } catch is CancellationError {
                if Task.isCancelled { return }
            } catch {
                if Task.isCancelled { return }
                saveFailed = true
                if change == version { break }
            }
        } while saved < change
        write = nil
        if backgroundTask != .invalid {
            await shared.worker?.value
            endBackgroundTask()
        }
    }

    func flush(background: Bool = false) {
        shared.flush()
        guard saved != change || shared.unsaved else { return }
        if background, backgroundTask == .invalid {
            backgroundTask = UIApplication.shared.beginBackgroundTask {
                self.endBackgroundTask()
            }
        }
        if saved != change {
            write?.cancel()
            write = Task(priority: .medium) { await persist() }
        } else if background {
            Task { await shared.worker?.value; endBackgroundTask() }
        }
    }

    func reviewedBook(_ revision: UInt64) async throws -> Data {
        guard local.revision == revision else { throw SyncFailure.stale }
        flush()
        await write?.value
        guard !saveFailed, saved == change, local.revision == revision else { throw SyncFailure.stale }
        let bytes = try await library.save(local)
        guard local.revision == revision else { throw SyncFailure.stale }
        return bytes
    }

    private func endBackgroundTask() {
        if backgroundTask != .invalid {
            UIApplication.shared.endBackgroundTask(backgroundTask)
            backgroundTask = .invalid
        }
    }
}
