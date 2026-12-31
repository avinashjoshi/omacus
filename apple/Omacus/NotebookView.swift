import SwiftUI

@main
struct OmacusApp: App {
    @State private var workspace = Workspace()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            NotebookView(workspace: workspace)
                .background(RegionReader(regions: $workspace.regions))
                .task { await workspace.open() }
                .onChange(of: phase) {
                    if phase != .active { workspace.flush(background: true) }
                }
        }
    }
}

struct NotebookView: View {
    let workspace: Workspace
    @State private var showingPages = false
    @State private var quickAfterDismiss = false
    @State private var collapsed = false

    var body: some View {
        Group {
            if workspace.openFailed {
                VStack(spacing: Theme.inset) {
                    Text("Couldn’t open your pages. The saved copy hasn’t changed.")
                    Button("Try again") { Task { await workspace.open() } }
                        .frame(minHeight: Theme.touch)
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
                .sheet(isPresented: $showingPages, onDismiss: {
                    if quickAfterDismiss {
                        quickAfterDismiss = false
                        workspace.startQuickCalculation()
                    }
                }) { pages.presentationDragIndicator(.visible) }
            }
        }
        .font(Theme.label)
        .foregroundStyle(Color(Theme.fg))
        .tint(Color(Theme.accent))
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color(Theme.bg).ignoresSafeArea())
        .onOpenURL { url in
            guard QuickCalculation.matches(url) else { return }
            if showingPages {
                quickAfterDismiss = true
                showingPages = false
            } else {
                workspace.startQuickCalculation()
            }
        }
    }

    private var pages: some View {
        VStack(alignment: .leading, spacing: Theme.gap) {
            HStack {
                Text("On this device").font(Theme.title)
                Spacer()
                if showingPages {
                    Button("Done") { showingPages = false }.frame(minHeight: Theme.touch)
                }
            }.frame(minHeight: Theme.touch).padding(.horizontal, Theme.gap)
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(workspace.state.pages) { page in
                        let selected = workspace.state.page.id == page.id
                        Button {
                            guard let index = workspace.state.pages.firstIndex(where: { $0.id == page.id })
                            else { return }
                            workspace.select(index)
                            showingPages = false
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
                    }
                }
            }
        }
        .padding(Theme.gap)
        .background(Color(Theme.side).ignoresSafeArea())
    }

    private func notebook(wide: Bool) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: Theme.gap) {
                if workspace.state.returnID != nil {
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
                        showingPages = true
                    }
                } label: {
                    Image(systemName: "sidebar.left").frame(width: Theme.touch, height: Theme.touch)
                }
                .accessibilityLabel("Pages")
                .keyboardShortcut("b")
                Text(workspace.state.page.title).font(Theme.title).lineLimit(1)
                Spacer(minLength: 0)
                if workspace.copied != nil {
                    Text("Copied").font(Theme.caption).foregroundStyle(Color(Theme.dim))
                }
                Button { workspace.addPage() } label: {
                    Image(systemName: "plus").frame(width: Theme.touch, height: Theme.touch)
                }
                .accessibilityLabel("New page")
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
                       editing: workspace.editing, copied: workspace.copied, quickEntry: workspace.quickEntry)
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
