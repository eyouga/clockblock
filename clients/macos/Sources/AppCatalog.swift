// Names and icons of apps by bundle id, and the list of installed apps
// for pickers.

import AppKit

struct AppEntry: Identifiable, Hashable {
    let id: String
    let name: String
}

final class AppCatalog {
    static let shared = AppCatalog()

    private var names: [String: String] = [:]
    private var icons: [String: NSImage] = [:]
    private var cachedInstalled: [AppEntry]?
    /// What your other devices call the apps they have (`timeline.get`, `screentime.get`).
    var told: [String: String] = [:]

    func name(_ id: String) -> String {
        if let n = names[id] { return n == id ? told[id] ?? id : n }
        var n = id
        if let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) {
            n = FileManager.default.displayName(atPath: url.path)
            if n.hasSuffix(".app") { n = String(n.dropLast(4)) }
        }
        names[id] = n
        return n == id ? told[id] ?? id : n
    }

    func icon(_ id: String) -> NSImage? {
        if let i = icons[id] { return i }
        guard let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) else { return nil }
        let i = NSWorkspace.shared.icon(forFile: url.path)
        icons[id] = i
        return i
    }

    /// Installed and running apps, by name.
    var installed: [AppEntry] {
        if let c = cachedInstalled { return c }
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let dirs = ["/Applications", "/Applications/Utilities", "/Applications/Nix Apps",
                    "/System/Applications", "/System/Applications/Utilities",
                    home + "/Applications", home + "/Applications/Home Manager Apps"]
        var found: [String: String] = [:]
        for dir in dirs {
            let items = (try? FileManager.default.contentsOfDirectory(atPath: dir)) ?? []
            for item in items where item.hasSuffix(".app") {
                let url = URL(fileURLWithPath: dir).appendingPathComponent(item)
                if let id = Bundle(url: url)?.bundleIdentifier, found[id] == nil {
                    found[id] = String(item.dropLast(4))
                }
            }
        }
        for app in NSWorkspace.shared.runningApplications where app.activationPolicy == .regular {
            if let id = app.bundleIdentifier, found[id] == nil {
                found[id] = app.localizedName ?? id
            }
        }
        let list = found.map { AppEntry(id: $0.key, name: $0.value) }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        cachedInstalled = list
        return list
    }
}
