import SwiftUI
import OSLog

@MainActor
func traceFocus(_ label: String, _ editor: UITextView?) {
    let window = editor?.window
    let scene = window?.windowScene ?? UIApplication.shared.connectedScenes.first
    let message = "\(label) scene=\(scene?.activationState.rawValue ?? -9) attached=\(window != nil) key=\(window?.isKeyWindow == true) responder=\(editor?.isFirstResponder == true)"
    #if DEBUG && targetEnvironment(simulator)
    let line = "QuickProbe \(Date.timeIntervalSinceReferenceDate) \(ProcessInfo.processInfo.processIdentifier) \(message)"
    Logger(subsystem: "com.omacus.focus", category: "events").notice("\(line, privacy: .public)")
    let url = URL.cachesDirectory.appendingPathComponent("quick-focus-probe.log")
    if let stream = OutputStream(url: url, append: true) {
        stream.open()
        let bytes = Array((line + "\n").utf8)
        _ = stream.write(bytes, maxLength: bytes.count)
        stream.close()
    }
    #endif
}

struct EditorView: UIViewRepresentable {
    let workspace: Workspace
    let page: Page
    let answers: Answers?
    let editing: Bool
    let copied: Int?
    let quickEntry: Int
    let shared: Bool
    let replacement: Int
    let blocked: Bool

    func makeUIView(context: Context) -> EditorPane {
        EditorPane(workspace)
    }

    func updateUIView(_ pane: EditorPane, context: Context) {
        pane.display(page, answers: answers, copied: copied, quickEntry: quickEntry)
        if pane.editor.isEditable == blocked { pane.editor.isEditable = !blocked }
        if !blocked, editing, workspace.editing, !pane.editor.isFirstResponder {
            pane.editor.becomeFirstResponder()
        }
    }
}

final class PageEditor: UITextView {
    var resized = false

    override func becomeFirstResponder() -> Bool {
        traceFocus("request", self)
        let accepted = super.becomeFirstResponder()
        traceFocus("result=\(accepted)", self)
        return accepted
    }

    override func resignFirstResponder() -> Bool {
        traceFocus("resign", self)
        return super.resignFirstResponder()
    }

    override var bounds: CGRect {
        didSet {
            if bounds.size != oldValue.size { resized = true }
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if resized {
            resized = false
            if isFirstResponder { scrollRangeToVisible(selectedRange) }
        }
    }
}

final class EditorPane: UIView, UITextViewDelegate, NSLayoutManagerDelegate {
    let editor = PageEditor(usingTextLayoutManager: false)
    private let workspace: Workspace
    private var pageID: String?
    private var shared = false
    private var replacement = 0
    private var quickEntry = 0
    private var revision: UInt64?
    private var copied: Int?
    private var buttons: [Int: UIButton] = [:]
    private var heights: [Int: CGFloat] = [:]
    private var ends: [Int] = []
    private var answerWidth: CGFloat = 0
    private let hint = UILabel()

    init(_ workspace: Workspace) {
        self.workspace = workspace
        super.init(frame: .zero)
        clipsToBounds = true
        editor.backgroundColor = Theme.bg
        editor.tintColor = Theme.accent
        editor.textColor = Theme.fg
        editor.font = Theme.mono
        editor.textContainer.lineFragmentPadding = 0
        editor.keyboardDismissMode = .interactive
        editor.autocorrectionType = .no
        editor.autocapitalizationType = .none
        editor.spellCheckingType = .no
        editor.smartDashesType = .no
        editor.smartQuotesType = .no
        editor.smartInsertDeleteType = .no
        editor.accessibilityLabel = "Page text"
        editor.accessibilityIdentifier = "editor"
        editor.layoutManager.delegate = self
        workspace.editor = editor
        addSubview(editor)
        hint.font = Theme.mono
        hint.textColor = Theme.dim
        hint.text = "Try 12 × 50"
        hint.isUserInteractionEnabled = false
        addSubview(hint)
        for event in [UIWindow.didBecomeKeyNotification, UIWindow.didResignKeyNotification,
                      UIScene.didActivateNotification, UIScene.willDeactivateNotification,
                      UIScene.didEnterBackgroundNotification, UIScene.willEnterForegroundNotification,
                      UIResponder.keyboardDidShowNotification, UIResponder.keyboardDidHideNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(logFocus(_:)), name: event, object: nil)
        }
    }

    @objc private func logFocus(_ note: Notification) {
        traceFocus(note.name.rawValue, editor)
    }

    required init?(coder: NSCoder) { nil }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        traceFocus("window", editor)
        if window != nil, workspace.editing { editor.becomeFirstResponder() }
    }

    func display(_ page: Page, answers: Answers?, copied: Int?, quickEntry: Int) {
        let switching = pageID != page.id || shared != workspace.sharing || self.quickEntry != quickEntry
        let replacing = replacement != workspace.replacement
        if switching || replacing {
            editor.delegate = nil
            pageID = page.id
            shared = workspace.sharing
            replacement = workspace.replacement
            self.quickEntry = quickEntry
            let offset = editor.contentOffset
            editor.undoManager?.removeAllActions()
            editor.text = page.text
            let range = workspace.state.selection
            editor.selectedRange = Range(range, in: page.text) == nil
                ? NSRange(location: 0, length: 0) : range
            editor.contentOffset = switching ? .zero : offset
            editor.delegate = self
        }
        hint.isHidden = !page.text.isEmpty || editor.isFirstResponder
        guard switching || replacing || revision != answers?.revision || self.copied != copied else { return }
        self.copied = copied
        rebuild(answers)
        if switching || replacing { editor.scrollRangeToVisible(editor.selectedRange) }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let width = floor((bounds.width - 2 * Theme.inset) * 0.39)
        if width > 0, width != answerWidth {
            answerWidth = width
            editor.textContainerInset = UIEdgeInsets(top: Theme.gap, left: Theme.inset,
                bottom: Theme.touch, right: width + Theme.inset + Theme.gap)
            rebuild(workspace.answers)
        }
        editor.frame = bounds
        hint.frame = CGRect(x: Theme.inset, y: Theme.gap, width: bounds.width - 2 * Theme.inset,
                            height: Theme.touch)
        align()
    }

    private func rebuild(_ answers: Answers?) {
        buttons.values.forEach { $0.removeFromSuperview() }
        buttons.removeAll()
        revision = answers?.revision
        guard let answers, answers.id == pageID, answerWidth > 0 else { return }
        let text = editor.text as NSString
        ends = []
        var start = 0
        for (line, value) in answers.lines.enumerated() {
            let next = text.range(of: "\n", options: [],
                                  range: NSRange(location: start, length: text.length - start))
            let end = next.location == NSNotFound ? text.length : next.location
            ends.append(end)
            start = min(end + 1, text.length)
            guard let value else { continue }
            let button = UIButton(type: .custom)
            button.titleLabel?.font = Theme.mono
            button.titleLabel?.lineBreakMode = .byCharWrapping
            button.titleLabel?.numberOfLines = 0
            button.titleLabel?.textAlignment = .right
            button.contentHorizontalAlignment = .right
            button.setTitle(answerLabel(value), for: .normal)
            button.setTitleColor(copied == line ? Theme.dim : Theme.accent, for: .normal)
            button.accessibilityIdentifier = "answer-\(line)"
            button.accessibilityLabel = "Copy \(value)"
            let version = answers.revision
            button.addAction(UIAction { [weak self] _ in
                self?.workspace.copy(line, revision: version)
            }, for: .touchUpInside)
            buttons[line] = button
            addSubview(button)
        }
        var measured: [Int: CGFloat] = [:]
        for (line, button) in buttons {
            let size = button.titleLabel?.sizeThatFits(
                CGSize(width: answerWidth, height: .greatestFiniteMagnitude)) ?? .zero
            let height = max(Theme.touch, ceil(size.height) + Theme.gap)
            button.bounds.size = CGSize(width: answerWidth, height: height)
            measured[min(ends[line], text.length - 1)] = height
        }
        if measured != heights {
            heights = measured
            editor.layoutManager.invalidateLayout(
                forCharacterRange: NSRange(location: 0, length: text.length), actualCharacterRange: nil)
        }
        setNeedsLayout()
    }

    private func answerLabel(_ value: String) -> String {
        let pieces = value.split(separator: ",", omittingEmptySubsequences: false)
        var label = "= " + pieces[0]
        var row = label
        for (i, piece) in pieces.dropFirst().enumerated() {
            let candidate = row + "," + piece
            let trial = candidate + (i + 2 < pieces.count ? "," : "")
            if (trial as NSString).size(withAttributes: [.font: Theme.mono]).width > answerWidth {
                label += ",\n" + piece
                row = String(piece)
            } else {
                label += "," + piece
                row = candidate
            }
        }
        return label
    }

    func layoutManager(_ manager: NSLayoutManager, shouldSetLineFragmentRect rect: UnsafeMutablePointer<CGRect>,
                       lineFragmentUsedRect used: UnsafeMutablePointer<CGRect>,
                       baselineOffset baseline: UnsafeMutablePointer<CGFloat>,
                       in container: NSTextContainer, forGlyphRange range: NSRange) -> Bool {
        guard range.length > 0 else { return false }
        let last = manager.characterIndexForGlyph(at: NSMaxRange(range) - 1)
        let height = heights[last] ?? Theme.touch
        let extra = max(0, height - rect.pointee.height)
        baseline.pointee += extra / 2
        rect.pointee.size.height += extra
        used.pointee.size.height += extra
        return true
    }

    private func align() {
        guard revision == workspace.state.revision, !buttons.isEmpty else { return }
        let layout = editor.layoutManager
        for (line, button) in buttons {
            let last = min(ends[line], editor.textStorage.length - 1)
            guard last >= 0 else { continue }
            let glyph = layout.glyphIndexForCharacter(at: last)
            let row = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
            button.center = CGPoint(x: bounds.width - Theme.inset - answerWidth / 2,
                                    y: row.midY + editor.textContainerInset.top - editor.contentOffset.y)
        }
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { setNeedsLayout() }

    func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange,
                  replacementText text: String) -> Bool {
        guard text.utf8.contains(13), range == textView.selectedRange,
              textView.markedTextRange == nil else { return true }
        textView.insertText(text.replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n"))
        return false
    }

    func textViewDidChange(_ textView: UITextView) {
        guard pageID == workspace.state.page.id, shared == workspace.sharing else { return }
        workspace.edit(textView.text, selection: textView.selectedRange)
        rebuild(nil)
    }

    func textViewDidChangeSelection(_ textView: UITextView) {
        guard pageID == workspace.state.page.id, shared == workspace.sharing else { return }
        workspace.move(textView.selectedRange)
    }

    func textViewDidBeginEditing(_ textView: UITextView) {
        traceFocus("begin", editor)
        hint.isHidden = true
        workspace.editing = true
    }

    func textViewDidEndEditing(_ textView: UITextView) {
        traceFocus("end", editor)
        workspace.editing = false
        hint.isHidden = !textView.text.isEmpty
    }
}
