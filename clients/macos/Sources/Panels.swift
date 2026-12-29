// Windows the helper shows: block notice, friction countdown, toasts and
// the bypass dialog. Plain AppKit, no storyboard.

import AppKit

private func label(_ text: String, size: CGFloat = 13, bold: Bool = false) -> NSTextField {
    let l = NSTextField(wrappingLabelWithString: text)
    l.font = bold ? .boldSystemFont(ofSize: size) : .systemFont(ofSize: size)
    l.preferredMaxLayoutWidth = 380
    return l
}

/// A centered floating panel with a title, a body and buttons.
final class NoticePanel: NSPanel {
    private var actions: [() -> Void] = []
    private let bodyLabel: NSTextField
    private var buttons: [NSButton] = []
    private let stack = NSStackView()
    private var input: TypedField?

    init(title: String, body: String, buttons titles: [(String, () -> Void)]) {
        bodyLabel = label(body)
        super.init(contentRect: NSRect(x: 0, y: 0, width: 440, height: 180),
                   styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        isFloatingPanel = true
        level = .modalPanel
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        titleVisibility = .hidden
        titlebarAppearsTransparent = true
        isReleasedWhenClosed = false

        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 28, left: 24, bottom: 20, right: 24)
        stack.addArrangedSubview(label(title, size: 17, bold: true))
        stack.addArrangedSubview(bodyLabel)

        let row = NSStackView()
        row.orientation = .horizontal
        row.spacing = 8
        for (i, (t, action)) in titles.enumerated() {
            let b = NSButton(title: t, target: self, action: #selector(pressed(_:)))
            b.tag = i
            b.bezelStyle = .rounded
            if i == titles.count - 1 { b.keyEquivalent = "\r" }
            actions.append(action)
            buttons.append(b)
            row.addArrangedSubview(b)
        }
        stack.addArrangedSubview(row)
        contentView = stack
        setContentSize(stack.fittingSize)
        center()
    }

    func setBody(_ text: String) {
        bodyLabel.stringValue = text
        setContentSize(contentView?.fittingSize ?? frame.size)
    }

    /// Adds a field to type in, between the text and the buttons.
    func addInput(changed: @escaping (String) -> Void) {
        let f = TypedField(changed: changed)
        input = f
        stack.insertArrangedSubview(f, at: 2)
        f.widthAnchor.constraint(equalToConstant: 380).isActive = true
        setContentSize(stack.fittingSize)
        makeFirstResponder(f)
    }

    var typed: String { input?.stringValue ?? "" }

    // A borderless title bar would refuse the keyboard.
    override var canBecomeKey: Bool { true }

    func setEnabled(_ enabled: Bool, button i: Int) {
        if i < buttons.count { buttons[i].isEnabled = enabled }
    }

    func setTitle(_ t: String, button i: Int) {
        if i < buttons.count { buttons[i].title = t }
    }

    @objc private func pressed(_ sender: NSButton) {
        actions[sender.tag]()
    }

    func show() {
        NSApp.activate(ignoringOtherApps: true)
        makeKeyAndOrderFront(nil)
    }
}

/// A field to type a sentence in: pasting it would not be typing it.
private final class TypedField: NSTextField, NSTextFieldDelegate {
    private var before = ""
    private let changed: (String) -> Void
    private static let longestWord = 20

    init(changed: @escaping (String) -> Void) {
        self.changed = changed
        super.init(frame: .zero)
        delegate = self
        font = .systemFont(ofSize: 14)
    }

    required init?(coder: NSCoder) { nil }

    func controlTextDidChange(_ n: Notification) {
        if stringValue.count - before.count > Self.longestWord { stringValue = before }
        before = stringValue
        changed(before)
    }
}

/// Short message in the top-right corner, gone after a few seconds.
enum Toast {
    private static var current: NSPanel?

    static func show(_ title: String, _ body: String, seconds: Double = 6) {
        current?.close()
        let p = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 340, height: 70),
                        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        p.level = .statusBar
        p.isFloatingPanel = true
        p.hasShadow = true
        p.backgroundColor = .clear
        p.isOpaque = false
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        p.isReleasedWhenClosed = false

        let box = NSVisualEffectView()
        box.material = .hudWindow
        box.state = .active
        box.wantsLayer = true
        box.layer?.cornerRadius = 12
        let stack = NSStackView()
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 4
        stack.edgeInsets = NSEdgeInsets(top: 12, left: 16, bottom: 12, right: 16)
        stack.addArrangedSubview(label(title, bold: true))
        stack.addArrangedSubview(label(body, size: 12))
        stack.translatesAutoresizingMaskIntoConstraints = false
        box.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: box.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: box.trailingAnchor),
            stack.topAnchor.constraint(equalTo: box.topAnchor),
            stack.bottomAnchor.constraint(equalTo: box.bottomAnchor),
            box.widthAnchor.constraint(equalToConstant: 340),
        ])
        p.contentView = box
        p.setContentSize(box.fittingSize)
        if let screen = NSScreen.main {
            let f = screen.visibleFrame
            p.setFrameOrigin(NSPoint(x: f.maxX - p.frame.width - 16, y: f.maxY - p.frame.height - 12))
        }
        p.orderFrontRegardless()
        current = p
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) {
            if current === p {
                p.close()
                current = nil
            }
        }
    }
}

/// Asks for a bypass reason and duration. Returns nil if cancelled.
func askBypass(scopeText: String, minReason: Int) -> (reason: String, duration: String)? {
    NSApp.activate(ignoringOtherApps: true)
    let alert = NSAlert()
    alert.messageText = "Emergency bypass"
    alert.informativeText = "\(scopeText) This is always possible, and it is logged. Why do you need it?"
    alert.addButton(withTitle: "Start bypass")
    alert.addButton(withTitle: "Cancel")

    let reason = NSTextField(frame: NSRect(x: 0, y: 30, width: 300, height: 24))
    reason.placeholderString = "Reason (at least \(minReason) characters)"
    let duration = NSPopUpButton(frame: NSRect(x: 0, y: 0, width: 140, height: 26))
    let choices = ["5m", "15m", "30m", "1h"]
    duration.addItems(withTitles: ["5 minutes", "15 minutes", "30 minutes", "1 hour"])
    duration.selectItem(at: 1)
    let box = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 56))
    box.addSubview(reason)
    box.addSubview(duration)
    alert.accessoryView = box
    alert.window.initialFirstResponder = reason

    guard alert.runModal() == .alertFirstButtonReturn else { return nil }
    return (reason.stringValue, choices[max(0, duration.indexOfSelectedItem)])
}

func showError(_ title: String, _ message: String) {
    NSApp.activate(ignoringOtherApps: true)
    let a = NSAlert()
    a.messageText = title
    a.informativeText = message
    a.alertStyle = .warning
    a.runModal()
}

func confirm(_ title: String, _ message: String, ok: String) -> Bool {
    NSApp.activate(ignoringOtherApps: true)
    let a = NSAlert()
    a.messageText = title
    a.informativeText = message
    a.addButton(withTitle: ok)
    a.addButton(withTitle: "Cancel")
    return a.runModal() == .alertFirstButtonReturn
}
