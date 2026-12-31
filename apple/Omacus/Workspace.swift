import SwiftUI
import UIKit

@MainActor @Observable
final class Workspace {
    private let library: Library
    private(set) var state = Notebook(pages: [], index: 0)
    private(set) var answers: Answers?
    private(set) var openFailed = false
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

    init(library: Library = Library()) {
        self.library = library
    }

    var line: Int {
        state.page.text.utf16.prefix(state.selection.location).reduce(0) { $1 == 10 ? $0 + 1 : $0 }
    }

    func open() async {
        guard state.pages.isEmpty else { return }
        openFailed = false
        do {
            state = try await library.open()
            if pendingQuick { startQuickCalculation() }
            else { changed() }
        } catch {
            openFailed = true
        }
    }

    func select(_ index: Int) {
        editor?.unmarkText()
        guard index != state.index else { return }
        state.returnID = nil
        state.index = index
        changed()
    }

    func startQuickCalculation() {
        pendingQuick = state.pages.isEmpty || showingPages
        if pendingQuick {
            showingPages = false
            return
        }
        editor?.unmarkText()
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

    func pagesDismissed() {
        if pendingQuick { startQuickCalculation() }
    }

    func returnToPage() {
        guard let id = state.returnID,
              let index = state.pages.firstIndex(where: { $0.id == id }) else { return }
        select(index)
        editing = true
    }

    func addPage() {
        editor?.unmarkText()
        state.pages.append(Page())
        select(state.pages.count - 1)
        editing = true
    }

    func edit(_ text: String, selection: NSRange) {
        state.pages[state.index].text = text
        state.selection = selection
        changed()
    }

    func move(_ range: NSRange) {
        guard range.location != NSNotFound, state.selection != range else { return }
        state.selection = range
        scheduleWrite()
    }

    private func changed() {
        state.revision += 1
        answers = nil
        copied = nil
        recalculate()
        scheduleWrite()
    }

    func recalculate() {
        calculation?.cancel()
        calculationFailed = false
        calculation = Task(priority: .medium) { [state] in
            do {
                let result = try await library.calculate(state)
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
                try await library.save(state)
                guard !Task.isCancelled else { return }
                saved = version
                saveFailed = false
            } catch is CancellationError {
                if Task.isCancelled { return }
            } catch {
                if Task.isCancelled { return }
                saveFailed = true
                if change == version { break }
            }
        } while saved < change
        write = nil
        endBackgroundTask()
    }

    func flush(background: Bool = false) {
        guard saved != change else { return }
        if background, backgroundTask == .invalid {
            backgroundTask = UIApplication.shared.beginBackgroundTask {
                self.endBackgroundTask()
            }
        }
        write?.cancel()
        write = Task(priority: .medium) { await persist() }
    }

    private func endBackgroundTask() {
        if backgroundTask != .invalid {
            UIApplication.shared.endBackgroundTask(backgroundTask)
            backgroundTask = .invalid
        }
    }
}
