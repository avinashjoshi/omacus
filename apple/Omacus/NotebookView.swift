import SwiftUI

private extension Page {
    var sharedRow: String { "shared-" + id }
    var localRow: String { "local-" + id }
}

@main
struct OmacusApp: App {
    #if DEBUG && targetEnvironment(simulator)
    @State private var workspace = SimulatorPeer.workspace() ?? Workspace()
    #else
    @State private var workspace = Workspace()
    #endif
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            NotebookView(workspace: workspace)
                .background(RegionReader(regions: $workspace.regions))
                .task { await workspace.open() }
                .onOpenURL { url in
                    if QuickCalculation.matches(url) { workspace.startQuickCalculation() }
                }
                .onChange(of: phase) {
                    if phase != .active {
                        workspace.shared.leaveForeground()
                        workspace.flush(background: true)
                    } else {
                        workspace.shared.foreground = true
                        workspace.focusEditorIfNeeded()
                    }
                }
        }
    }
}

struct NotebookView: View {
    @Bindable var workspace: Workspace
    @State private var collapsed = false

    var body: some View {
        Group {
            if let failure = workspace.openFailure {
                VStack(spacing: Theme.inset) {
                    switch failure {
                    case .local: Text("Couldn’t open your pages. The saved copy hasn’t changed.")
                    case .protectedCopy: Text("Couldn’t open your shared pages. Unlock this device and try again.")
                    case .missingPage: Text("The last shared page is missing.")
                    }
                    if failure != .local {
                        Button("Open local pages") { Task { await workspace.open(localOnly: true) } }
                            .frame(minHeight: Theme.touch)
                    }
                    if failure != .missingPage {
                        Button("Try again") { Task { await workspace.open() } }
                            .frame(minHeight: Theme.touch)
                    }
                }
                .padding(Theme.inset)
            } else if workspace.state.pages.isEmpty {
                ProgressView()
            } else {
                GeometryReader { geometry in
                    let panes = workspace.regions.panes(in: geometry.size, collapsed: collapsed)
                    ZStack(alignment: .topLeading) {
                        if let sidebar = panes.sidebar {
                            pages
                                .frame(width: sidebar.width, height: sidebar.height)
                                .offset(x: sidebar.minX, y: sidebar.minY)
                        }
                        notebook(wide: panes.canCollapse)
                            .frame(width: panes.page.width, height: panes.page.height)
                            .offset(x: panes.page.minX, y: panes.page.minY)
                    }
                    .frame(width: geometry.size.width, height: geometry.size.height, alignment: .topLeading)
                }
                .sheet(isPresented: $workspace.showingPages, onDismiss: workspace.pagesDismissed) {
                    pages.presentationDragIndicator(.visible)
                }
                .sheet(isPresented: $workspace.showingSync, onDismiss: workspace.pagesDismissed) {
                    SyncSheet(workspace: workspace)
                }
            }
        }
        .font(Theme.label)
        .foregroundStyle(Color(Theme.fg))
        .tint(Color(Theme.accent))
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(Theme.bg).ignoresSafeArea())
    }

    private var pages: some View {
        VStack(alignment: .leading, spacing: Theme.gap) {
            HStack {
                Text("Pages").font(Theme.title)
                Spacer()
                if workspace.showingPages {
                    Button("Done") { workspace.showingPages = false }.frame(minHeight: Theme.touch)
                }
            }.frame(minHeight: Theme.touch).padding(.horizontal, Theme.gap)
            ScrollView {
                LazyVStack(spacing: 0) {
                    if workspace.shared.saved != nil {
                        group("Shared", book: workspace.shared.book, shared: true)
                    }
                    group("On this device", book: workspace.local, shared: false)
                }
            }
            Button(action: workspace.showSync) {
                HStack(spacing: Theme.gap) {
                    Image(systemName: "arrow.triangle.2.circlepath")
                    Text("Sync")
                    Spacer(minLength: 0)
                    if workspace.shared.saved != nil || workspace.shared.failure != nil {
                        Text(workspace.shared.status).font(Theme.caption)
                            .foregroundStyle(Color(workspace.shared.failure == nil ? Theme.dim : Theme.danger))
                    }
                }
                .padding(.horizontal, Theme.gap)
                .frame(minHeight: Theme.touch)
                .contentShape(Rectangle())
            }
            .accessibilityIdentifier("pages-sync")
            Link(destination: URL(string: "https://omacus.com/privacy/#ios")!) {
                HStack(spacing: Theme.gap) {
                    Image(systemName: "arrow.up.right.square").accessibilityHidden(true)
                    Text("Privacy policy")
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, Theme.gap)
                .frame(minHeight: Theme.touch)
                .contentShape(Rectangle())
            }
            .accessibilityHint("Opens omacus.com in your browser")
            .accessibilityIdentifier("pages-privacy")
        }
        .padding(Theme.gap)
        .background(Color(Theme.side).ignoresSafeArea())
    }

    @ViewBuilder
    private func group(_ title: String, book: Notebook, shared: Bool) -> some View {
        Text(title).font(Theme.caption).foregroundStyle(Color(Theme.dim))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(Theme.gap)
        ForEach(book.pages, id: shared ? \.sharedRow : \.localRow) { page in
            let selected = workspace.sharing == shared && book.page.id == page.id
            Button {
                let current = shared ? workspace.shared.book : workspace.local
                guard let index = current.pages.firstIndex(where: { $0.id == page.id })
                else { return }
                workspace.select(index, shared: shared)
                workspace.showingPages = false
            } label: {
                HStack(spacing: Theme.gap) {
                    Rectangle().fill(Color(Theme.accent))
                        .frame(width: 3, height: 16).opacity(selected ? 1 : 0)
                    Text(page.title).lineLimit(1)
                    Spacer()
                }
                .padding(.horizontal, Theme.gap)
                .frame(minHeight: Theme.touch)
                .foregroundStyle(Color(selected ? Theme.fg : Theme.dim))
                .background(selected ? Color(Theme.sel) : .clear,
                            in: RoundedRectangle(cornerRadius: Theme.gap))
                .contentShape(Rectangle())
            }
            .accessibilityAddTraits(selected ? .isSelected : [])
            .accessibilityIdentifier(shared ? page.sharedRow : page.localRow)
        }
    }

    private func notebook(wide: Bool) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: Theme.gap) {
                if workspace.hasReturn {
                    Button { workspace.returnToPage() } label: {
                        Image(systemName: "chevron.backward").frame(width: Theme.touch, height: Theme.touch)
                    }
                    .accessibilityLabel("Back to previous page")
                    .keyboardShortcut("[")
                }
                Button {
                    if wide { collapsed.toggle() }
                    else {
                        workspace.editor?.resignFirstResponder()
                        workspace.showingPages = true
                    }
                } label: {
                    Image(systemName: "sidebar.left").frame(width: Theme.touch, height: Theme.touch)
                }
                .accessibilityLabel("Pages")
                .keyboardShortcut("b")
                VStack(alignment: .leading, spacing: 0) {
                    Text(workspace.state.page.title).font(Theme.title).lineLimit(1)
                    if workspace.shared.saved != nil {
                        Text(workspace.sharing ? "Shared" : "On this device").font(Theme.caption)
                            .foregroundStyle(Color(Theme.dim)).lineLimit(1)
                    }
                }
                Spacer(minLength: 0)
                if workspace.copied != nil {
                    Text("Copied").font(Theme.caption).foregroundStyle(Color(Theme.dim))
                }
                if workspace.sharing {
                    Button(workspace.shared.status, action: workspace.showSync)
                        .font(Theme.caption).frame(minWidth: Theme.touch, minHeight: Theme.touch)
                        .foregroundStyle(Color(workspace.shared.failure == nil ? Theme.accent : Theme.danger))
                        .accessibilityIdentifier("shared-status")
                        .fixedSize()
                }
                Button { workspace.addPage() } label: {
                    Image(systemName: "plus").frame(width: Theme.touch, height: Theme.touch)
                }
                .accessibilityLabel(workspace.shared.saved == nil ? "New page" : "New page on this device")
                .keyboardShortcut("n")
            }
            .padding(.horizontal, Theme.gap)
            rule
            if workspace.saveFailed {
                error("Couldn’t save your pages.") { workspace.flush() }
            }
            if workspace.calculationFailed {
                error("Couldn’t calculate this page.") { workspace.recalculate() }
            }
            EditorView(workspace: workspace, page: workspace.state.page, answers: workspace.answers,
                       editing: workspace.editing, copied: workspace.copied, quickEntry: workspace.quickEntry,
                       shared: workspace.sharing, replacement: workspace.replacement,
                       blocked: workspace.sharing && workspace.shared.blocked)
                .frame(maxWidth: 832, maxHeight: .infinity)
                .frame(maxWidth: .infinity, alignment: .leading)
            if workspace.editing {
                rule
                entryBar
            }
        }
    }

    private var rule: some View {
        Rectangle().fill(Color(Theme.line)).frame(height: 1)
    }

    private func error(_ message: String, retry: @escaping () -> Void) -> some View {
        HStack {
            Text(message).foregroundStyle(Color(Theme.danger))
            Spacer()
            Button("Retry", action: retry).frame(minHeight: Theme.touch)
        }.padding(.horizontal, Theme.inset)
    }

    private var entryBar: some View {
        let line = workspace.line
        let version = workspace.state.revision
        return HStack(spacing: Theme.gap) {
            Text("Line \(line + 1)").font(Theme.caption).foregroundStyle(Color(Theme.dim))
            Button {
                workspace.editor?.insertText(" × ")
            } label: {
                Text("×").font(Font(Theme.mono)).frame(width: Theme.touch, height: Theme.touch)
            }.accessibilityLabel("Multiply")
            if let value = workspace.answers?.value(line, in: workspace.state) {
                GeometryReader { space in
                    ScrollView(.horizontal, showsIndicators: false) {
                        Button {
                            workspace.copy(line, revision: version)
                        } label: {
                            HStack(spacing: Theme.gap) {
                                Image(systemName: workspace.copied == line ? "checkmark" : "doc.on.doc")
                                Text(value).font(Font(Theme.mono))
                            }
                            .frame(minWidth: max(Theme.touch, space.size.width),
                                   minHeight: Theme.touch, alignment: .trailing)
                            .contentShape(Rectangle())
                        }
                        .accessibilityIdentifier("copy-current")
                        .accessibilityLabel("Copy \(value)")
                    }
                }
                .frame(height: Theme.touch)
            } else {
                Spacer(minLength: 0)
            }
            Button("Done") { workspace.editor?.resignFirstResponder() }
                .frame(minWidth: Theme.touch, minHeight: Theme.touch)
                .keyboardShortcut(.escape, modifiers: [])
        }
        .padding(.horizontal, Theme.inset)
        .background(Color(Theme.side))
    }
}
