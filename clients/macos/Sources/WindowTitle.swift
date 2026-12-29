// Window titles for the timeline (ADR 0043). Reading them needs the
// Accessibility permission; without it, only apps are recorded.

import AppKit
import ApplicationServices

enum WindowTitle {
    static var allowed: Bool { AXIsProcessTrusted() }

    /// Shows the system's question, which leads to System Settings.
    static func askPermission() {
        let prompt = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
        _ = AXIsProcessTrustedWithOptions([prompt: true] as CFDictionary)
    }

    /// The title of the app's focused window, if it may be read. Never a
    /// browser's: it can't be told from a private window's, and the
    /// extension reports tabs.
    static func of(_ app: NSRunningApplication) -> String? {
        guard allowed, let id = app.bundleIdentifier, !isBrowser(id) else { return nil }
        let element = AXUIElementCreateApplication(app.processIdentifier)
        // An app that hangs must not hang us.
        AXUIElementSetMessagingTimeout(element, 0.25)
        var window: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXFocusedWindowAttribute as CFString, &window) == .success,
              let window = window, CFGetTypeID(window) == AXUIElementGetTypeID() else { return nil }
        let focused = window as! AXUIElement
        AXUIElementSetMessagingTimeout(focused, 0.25)
        var title: CFTypeRef?
        guard AXUIElementCopyAttributeValue(focused, kAXTitleAttribute as CFString, &title) == .success,
              let text = title as? String, !text.isEmpty else { return nil }
        return text
    }

    private static var browsers: (ids: Set<String>, at: Date) = ([], .distantPast)

    /// Any app that opens web pages, whichever they are; asked again every
    /// few minutes, since one can be installed meanwhile.
    static func isBrowser(_ id: String) -> Bool {
        if browsers.at.timeIntervalSinceNow < -300, let web = URL(string: "https://example.org") {
            let ids = NSWorkspace.shared.urlsForApplications(toOpen: web)
                .compactMap { Bundle(url: $0)?.bundleIdentifier?.lowercased() }
            browsers = (Set(ids), Date())
        }
        return browsers.ids.contains(id.lowercased())
    }
}
