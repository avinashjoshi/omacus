import SwiftUI

struct SyncSheet: View {
    let workspace: Workspace
    private var sync: SharedPages { workspace.shared }
    @Environment(\.scenePhase) private var phase
    @State private var code = ""
    @State private var name = UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
    @State private var pair: (id: UUID, match: PairingMatch)?
    @State private var approved = false
    @State private var review: Notebook?
    @State private var selected = Set<String>()
    @State private var error: String?
    @State private var retrySave = false
    @State private var operation: Task<Void, Never>?

    var body: some View {
        VStack(spacing: Theme.gap) {
            HStack {
                Text("Sync").font(Theme.title)
                Spacer()
                Button(pair == nil && operation == nil ? "Done" : "Cancel") {
                    workspace.showingSync = false
                }.frame(minHeight: Theme.touch)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: Theme.inset) {
                    if sync.saved != nil {
                        status
                    } else if !sync.ready {
                        if sync.failure != nil {
                            Text(sync.detail)
                            Button("Try again") { Task { await sync.open() } }.frame(minHeight: Theme.touch)
                        } else {
                            ProgressView()
                        }
                    } else if let pair {
                        if retrySave {
                            Text("Save the shared notebook").font(Theme.display)
                            action("Retry save") { finish(pair, retry: true) }
                        } else if let review {
                            choices(review, pair: pair)
                        } else {
                            compare(pair)
                        }
                    } else {
                        join
                    }
                    if let error {
                        Text(error).font(Theme.caption).foregroundStyle(Color(Theme.danger))
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.bottom, Theme.inset)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .padding(Theme.inset)
        .font(Theme.label)
        .foregroundStyle(Color(Theme.fg))
        .tint(Color(Theme.accent))
        .background(Color(Theme.bg).ignoresSafeArea())
        .onDisappear {
            operation?.cancel()
            if let pair { Task { await sync.client.cancel(pair.id) } }
        }
        .onChange(of: phase) {
            if phase == .background, operation != nil { workspace.showingSync = false }
        }
    }

    @ViewBuilder private var status: some View {
        Text(sync.status).font(Theme.display)
        if !sync.unsaved, sync.failure != nil {
            Text(sync.saved?.pending == true ? "Saved here · Changes pending" : "Saved here")
        }
        Text(sync.detail).foregroundStyle(Color(Theme.dim))
        action(sync.failure == nil ? "Sync now" : "Try again") { sync.syncNow() }
            .disabled(sync.exchanging)
        Text("Only shared pages sync. New pages and Quick calculation stay on this device.")
            .font(Theme.caption).foregroundStyle(Color(Theme.dim))
    }

    @ViewBuilder private var join: some View {
        Text("Join your shared pages").font(Theme.display)
        Text("On a device that already syncs, open Sync and choose Add a phone or computer.")
            .foregroundStyle(Color(Theme.dim))
        VStack(alignment: .leading, spacing: Theme.gap) {
            Text("Join code")
            SecureField("12 characters", text: $code)
                .textContentType(.oneTimeCode)
                .textInputAutocapitalization(.characters)
                .autocorrectionDisabled()
                .privacySensitive()
                .accessibilityIdentifier("join-code")
                .modifier(Field())
        }
        VStack(alignment: .leading, spacing: Theme.gap) {
            Text("Device name")
            TextField("Name on other devices", text: $name).modifier(Field())
        }
        action("Request to join") {
            let value = code.trimmingCharacters(in: .whitespacesAndNewlines)
            code = ""
            error = nil
            operation = Task {
                defer { operation = nil }
                do {
                    let result = try await sync.client.request(code: value, name: name)
                    guard !Task.isCancelled else { await sync.client.cancel(result.id); return }
                    pair = result
                } catch {
                    self.error = error as? SyncFailure == .offline
                        ? "Couldn’t connect. Check your connection and enter the code again."
                        : "Couldn’t join. Check the code on the other device and try again."
                }
            }
        }.disabled(code.isEmpty || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    @ViewBuilder private func compare(_ pair: (id: UUID, match: PairingMatch)) -> some View {
        Text("Compare both devices").font(Theme.display)
        Text("Only approve on the other device if all six digits and four words match.")
        VStack(spacing: Theme.gap) {
            Text(pair.match.numbers).font(Theme.display)
            Text(pair.match.words).font(Font(Theme.mono)).multilineTextAlignment(.center)
        }
        .privacySensitive()
        .opacity(phase == .active ? 1 : 0)
        .accessibilityHidden(phase != .active)
        .frame(maxWidth: .infinity)
        .padding(.vertical, Theme.inset)
        .background(Color(Theme.side), in: RoundedRectangle(cornerRadius: Theme.gap))
        if approved {
            action("They match") { review = workspace.local }
        } else if error == nil {
            Text("Waiting for approval…").foregroundStyle(Color(Theme.dim))
                .task(id: phase) {
                    guard phase == .active else { return }
                    do {
                        while !Task.isCancelled {
                            if try await sync.client.approved(pair.id) {
                                if !Task.isCancelled { approved = true }
                                return
                            }
                            try await Task.sleep(for: .seconds(2))
                        }
                    } catch {
                        if !Task.isCancelled { self.error = "Couldn’t confirm approval. Cancel and get a new code." }
                    }
                }
        }
        Button("They don’t match") { workspace.showingSync = false }
            .frame(minHeight: Theme.touch)
    }

    @ViewBuilder private func choices(_ book: Notebook, pair: (id: UUID, match: PairingMatch)) -> some View {
        Text("Copy local pages?").font(Theme.display)
        Text("Only the pages you choose get a shared copy. Originals stay on this device and won’t sync.")
            .foregroundStyle(Color(Theme.dim))
        VStack(spacing: 0) {
            ForEach(book.pages.filter { $0.id != Page.quickID }) { page in
                let checked = selected.contains(page.id)
                Button {
                    if checked { selected.remove(page.id) } else { selected.insert(page.id) }
                } label: {
                    HStack(spacing: Theme.gap) {
                        Image(systemName: checked ? "checkmark.square" : "square")
                            .foregroundStyle(Color(Theme.accent))
                        Text(page.text.isEmpty ? page.title : String(page.text.prefix(160))).lineLimit(2)
                            .multilineTextAlignment(.leading)
                        Spacer()
                    }
                    .padding(Theme.gap)
                    .frame(minHeight: Theme.touch)
                    .contentShape(Rectangle())
                }
                .accessibilityIdentifier("choose-" + page.id)
                .accessibilityAddTraits(checked ? .isSelected : [])
            }
        }
        .background(Color(Theme.side), in: RoundedRectangle(cornerRadius: Theme.gap))
        .disabled(operation != nil)
        action(selected.isEmpty ? "Join without copying" :
            "Join and copy \(selected.count) \(selected.count == 1 ? "page" : "pages")") {
            finish(pair, retry: false)
        }
    }

    private func finish(_ pair: (id: UUID, match: PairingMatch), retry: Bool) {
        guard let review else { return }
        error = nil
        operation = Task {
            defer { operation = nil }
            do {
                let joined: SharedNotebook
                if retry {
                    joined = try await sync.client.saveConfirmation(pair.id)
                } else {
                    let bytes = try await workspace.reviewedBook(review.revision)
                    try Task.checkCancellation()
                    joined = try await sync.client.confirm(pair.id, matching: pair.match,
                                                          offline: bytes, selected: selected.sorted())
                }
                self.pair = nil
                sync.joined(joined)
                if !Task.isCancelled {
                    if let index = joined.pages.firstIndex(where: { selected.contains($0.id) }) ?? joined.pages.indices.first {
                        workspace.select(index, shared: true)
                    }
                    workspace.showingSync = false
                }
            } catch {
                switch error as? SyncFailure {
                case .protection:
                    retrySave = true
                    self.error = "Couldn’t save here. Unlock this device and retry before syncing."
                case .stale:
                    self.error = "Your pages changed or couldn’t be saved. Cancel and check them before joining."
                case .review, .conflict:
                    self.error = "Check for locked, deleted or conflicting pages on the other device before joining."
                default:
                    self.error = "Couldn’t join. Check your connection or cancel and get a new code."
                }
            }
        }
    }

    private func action(_ label: String, perform: @escaping () -> Void) -> some View {
        Button(action: perform) {
            Text(operation == nil ? label : "Working…")
                .frame(maxWidth: .infinity, minHeight: Theme.touch)
                .background(Color(Theme.accent), in: RoundedRectangle(cornerRadius: Theme.gap))
                .foregroundStyle(Color(Theme.onAccent))
        }
        .disabled(operation != nil || phase != .active)
    }

    private struct Field: ViewModifier {
        @FocusState private var focused: Bool
        func body(content: Content) -> some View {
            content.font(Font(Theme.mono)).padding(.horizontal, Theme.gap)
                .frame(minHeight: Theme.touch)
                .focused($focused)
                .overlay(RoundedRectangle(cornerRadius: Theme.gap)
                    .stroke(Color(focused ? Theme.accent : Theme.line)))
        }
    }
}
