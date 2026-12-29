// Where windows are (ADR 0055): whether a video beside the work can be seen.
// Only while a browser plays sound, and only positions: titles would need the
// Screen Recording permission, and are not asked for.

import AppKit

enum Screens {
    /// Ordinary windows, and those that stay above them, such as a floating
    /// video. Higher up are the Dock, the menu bar and menus.
    private static let layers = Int(CGWindowLevelForKey(.normalWindow))...Int(CGWindowLevelForKey(.floatingWindow))

    /// The screens and the windows on them, from front to back, for
    /// `activity.report`; the app only of windows of `ids` (lowercase).
    static func now(windowsOf ids: Set<String>) -> [String: Any] {
        let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
        let all = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
        var apps: [pid_t: String] = [:]
        let windows: [[String: Any]] = all.compactMap { w in
            guard let layer = w[kCGWindowLayer as String] as? Int, layers.contains(layer),
                  (w[kCGWindowAlpha as String] as? Double ?? 1) > 0.5,
                  let bounds = w[kCGWindowBounds as String] as? NSDictionary,
                  let at = CGRect(dictionaryRepresentation: bounds),
                  let pid = w[kCGWindowOwnerPID as String] as? pid_t else { return nil }
            let app = apps[pid] ?? NSRunningApplication(processIdentifier: pid)?.bundleIdentifier ?? ""
            apps[pid] = app
            var window = rect(at)
            if ids.contains(app.lowercased()) { window["app"] = app }
            if layer > layers.lowerBound { window["floating"] = true }
            return window
        }
        return ["displays": displays().map(rect), "windows": windows]
    }

    /// From the top left of the main one, as windows are.
    private static func displays() -> [CGRect] {
        var ids = [CGDirectDisplayID](repeating: 0, count: 16)
        var n: UInt32 = 0
        guard CGGetActiveDisplayList(UInt32(ids.count), &ids, &n) == .success else { return [] }
        return ids.prefix(Int(n)).map(CGDisplayBounds)
    }

    private static func rect(_ r: CGRect) -> [String: Any] {
        ["x": Int(r.minX), "y": Int(r.minY), "w": Int(r.width), "h": Int(r.height)]
    }
}
