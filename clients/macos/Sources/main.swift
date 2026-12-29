// clockblock macOS helper (ADR 0030): menu bar, foreground-app activity
// source, and app enforcer. It decides nothing: levels come from the
// daemon's desired state.

import AppKit

let helperBundleId = Bundle.main.bundleIdentifier ?? "org.clockblock.helper"

/// Never touched, whatever the state says (the daemon exempts them too).
let hardExempt: Set<String> = [
    helperBundleId.lowercased(), "com.apple.finder", "com.apple.loginwindow",
    "com.apple.systempreferences", "com.apple.dock", "com.apple.securityagent",
]

/// Away, for a daemon that can't tell from the time without input itself.
let afkAfter: Double = 180
/// Without input for this long, the next one is reported at once.
let returnAfter: Double = 60
let rulesFile = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("clockblock.yaml")

func socketPath() -> String {
    if let dir = ProcessInfo.processInfo.environment["CLOCKBLOCK_DIR"] {
        return dir + "/clockblockd.sock"
    }
    return FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Application Support/clockblock/clockblockd.sock").path
}

func dur(_ secs: Int) -> String {
    let h = secs / 3600, m = secs % 3600 / 60
    if h == 0 && m == 0 { return "\(secs)s" }
    if h == 0 { return "\(m)m" }
    return m == 0 ? "\(h)h" : String(format: "%dh%02dm", h, m)
}

/// Asks the running helper to show the control center.
let showControlCenter = Notification.Name("org.clockblock.helper.show")

/// One helper at a time. The LaunchAgent's copy runs in the background, but
/// launchd starts it without Launch Services, so opening Clockblock
/// (Spotlight, Finder, `open`) would start a second copy with a second
/// menu-bar icon. A copy opened by hand hands over to the running one, which
/// shows its window (ADR 0032); the agent's copy replaces any other.
/// Returns whether this copy should quit.
func handOverToRunningCopy() -> Bool {
    let me = NSRunningApplication.current.processIdentifier
    let others = NSRunningApplication.runningApplications(withBundleIdentifier: helperBundleId)
        .filter { $0.processIdentifier != me && !$0.isTerminated }
    guard let other = others.first else { return false }
    // launchd names its jobs' environment after their label.
    if ProcessInfo.processInfo.environment["XPC_SERVICE_NAME"] == helperBundleId {
        for o in others where !o.terminate() { o.forceTerminate() }
        return false
    }
    NSApp.yieldActivation(to: other)
    DistributedNotificationCenter.default().postNotificationName(
        showControlCenter, object: nil, userInfo: nil, deliverImmediately: true)
    return true
}

func idleSeconds() -> Double {
    CGEventSource.secondsSinceLastEventType(.combinedSessionState,
                                            eventType: CGEventType(rawValue: ~0)!)
}

final class Helper: NSObject, NSApplicationDelegate, NSMenuDelegate {
    let client = DaemonClient(path: socketPath())
    lazy var controlCenter = ControlCenterWindow(model: ControlCenter(client: client))
    var statusItem: NSStatusItem!
    var state = DesiredState()
    var status: [String: Any] = [:]
    var screenOff = false
    var locked = false
    /// The session said it is locked, so it also says when it no longer is.
    var lockSeen = false
    /// Whether the daemon keeps titles (ADR 0043): its answers say so.
    var wantsTitles = false
    var lastTitle: String?
    /// Whose windows it asks for, while one of them plays sound (ADR 0055).
    var windowsOf: Set<String> = []
    /// Time without input, as last reported.
    var lastIdle: Double = 0

    // Per-app enforcement memory, reset when the state changes.
    var warned: Set<String> = []
    var blockPanel: NoticePanel?
    var frictionPanel: NoticePanel?
    var reactivations: [String: [Date]] = [:]

    func applicationDidFinishLaunching(_ note: Notification) {
        if handOverToRunningCopy() { exit(0) }
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        statusItem.button?.title = "◷"
        let menu = NSMenu()
        menu.delegate = self
        statusItem.menu = menu

        let ws = NSWorkspace.shared.notificationCenter
        ws.addObserver(self, selector: #selector(appActivated(_:)),
                       name: NSWorkspace.didActivateApplicationNotification, object: nil)
        ws.addObserver(self, selector: #selector(screenSlept),
                       name: NSWorkspace.screensDidSleepNotification, object: nil)
        ws.addObserver(self, selector: #selector(screenWoke),
                       name: NSWorkspace.screensDidWakeNotification, object: nil)
        let dn = DistributedNotificationCenter.default()
        dn.addObserver(self, selector: #selector(screenLocked),
                       name: NSNotification.Name("com.apple.screenIsLocked"), object: nil)
        dn.addObserver(self, selector: #selector(screenUnlocked),
                       name: NSNotification.Name("com.apple.screenIsUnlocked"), object: nil)
        dn.addObserver(self, selector: #selector(openControlCenter), name: showControlCenter, object: nil)

        installMainMenu()
        client.onConnected = { [weak self] in
            self?.connected()
            if self?.controlCenter.isVisible == true { self?.controlCenter.model.refreshAll() }
        }
        client.onDisconnected = { [weak self] in
            self?.updateTitle()
            self?.controlCenter.model.connected = false
        }
        client.onNotification = { [weak self] method, params in
            self?.notification(method, params)
            if self?.controlCenter.isVisible == true { self?.controlCenter.model.daemonNotification(method) }
        }
        client.start()

        if CommandLine.arguments.contains("--open") { controlCenter.show() }
        Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in
            self?.report()
        }
        Timer.scheduledTimer(withTimeInterval: 15, repeats: true) { [weak self] _ in
            self?.refreshStatus()
        }
        Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            self?.enforceFrontmost()
            self?.reportNews()
        }
    }

    /// Opening the app again (Spotlight, Finder) shows the control center.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        controlCenter.show()
        return false
    }

    @objc func openControlCenter() { controlCenter.show() }
    @objc func openScreenTime() { controlCenter.show(.screenTime) }
    @objc func openRules() { controlCenter.show(.rules) }
    @objc func openChanges() { controlCenter.show(.changes) }

    // MARK: daemon

    func connected() {
        client.call("ipc.hello", ["min": "1.0", "max": "1.0", "client": "macos-helper"])
        client.call("state.subscribe") { [weak self] r in
            if case .success(let v) = r, let o = v as? [String: Any] { self?.apply(DesiredState(json: o)) }
        }
        report()
        refreshStatus()
    }

    func notification(_ method: String, _ params: Any) {
        switch method {
        case "state.changed":
            if let o = params as? [String: Any] { apply(DesiredState(json: o)) }
        case "notice":
            if let n = params as? [String: Any] { showNotice(n) }
        default:
            break
        }
    }

    func apply(_ s: DesiredState) {
        guard s.isNewer(than: state) else { return }
        state = s
        warned.removeAll()
        enforceFrontmost()
        refreshStatus()
    }

    func showNotice(_ n: [String: Any]) {
        let kind = n["kind"] as? String ?? ""
        switch kind {
        case "budget":
            let name = n["name"] as? String ?? "Budget"
            let left = n["left_secs"] as? Int
            let resets = n["window"] as? String == "visit"
                ? "Closed for a few minutes." : "Resets in \(dur(n["resets_in_secs"] as? Int ?? 0))."
            if n["videos"] is Int {
                switch Level(json: n["level"]) {
                case .warn: Toast.show(name, "Close to the last video")
                case .allow: break
                default: Toast.show(name, "That was the last video. \(resets)")
                }
                break
            }
            switch Level(json: n["level"]) {
            case .warn:
                Toast.show(name, left.map { "\(dur($0)) left" } ?? "Getting close to the limit")
            case .friction:
                Toast.show(name, "Limit reached. A short pause, then one more minute.")
            case .block:
                Toast.show(name, "Time is up. \(resets)")
            case .allow:
                break
            }
        case "earned":
            let left = (n["left_secs"] as? Int).map { " \(dur($0)) left." } ?? ""
            Toast.show("+\(dur(n["earned_secs"] as? Int ?? 0)) on \(n["budget"] as? String ?? "a budget")",
                       "Earned with \(n["name"] as? String ?? "useful time").\(left)"
                           + (n["full"] as? Bool == true ? " That is all there is to earn for now." : ""))
        case "progress_asked":
            Toast.show("\(n["name"] as? String ?? "An app") wants to report \(n["unit"] as? String ?? "results")",
                       "So they can earn time. Allow or refuse it in clockblock's settings.")
        case "change_applied":
            Toast.show("Rule change applied", n["summary"] as? String ?? "")
        case "bypass_started":
            Toast.show("Bypass started", "Everything allowed for a while. This is logged.")
        case "bypass_ended":
            Toast.show("Bypass ended", "Your rules apply again.")
        default:
            break
        }
        refreshStatus()
    }

    func refreshStatus() {
        client.call("status") { [weak self] r in
            if case .success(let v) = r, let o = v as? [String: Any] {
                self?.status = o
            }
            self?.updateTitle()
        }
    }

    func updateTitle() {
        guard let button = statusItem.button else { return }
        guard client.connected else {
            button.title = "◷ off"
            return
        }
        var title = "◷"
        let budgets = status["budgets"] as? [[String: Any]] ?? []
        let counting = budgets.filter { $0["counting"] as? Bool == true }
        if let tightest = counting.compactMap({ $0["left_secs"] as? Int }).min() {
            title += " " + dur(tightest)
        }
        if status["bypass"] is [String: Any] { title += " ⚑" }
        if state.defaultLevel != .allow { title += " ◉" }
        button.title = title
    }

    // MARK: activity source

    @objc func screenSlept() {
        screenOff = true
        report()
    }

    @objc func screenWoke() {
        screenOff = false
        report()
    }

    @objc func screenLocked() {
        locked = true
        lockSeen = false
        report()
    }

    @objc func screenUnlocked() {
        locked = false
        report()
    }

    /// Why nobody can be there, if so.
    func awayReason() -> String? {
        if locked {
            // In case the word that it was unlocked got lost: nothing would
            // count until the next time.
            let session = CGSessionCopyCurrentDictionary() as? [String: Any]
            let now = session?["CGSSessionScreenIsLocked"] as? Bool == true
            if lockSeen && !now { locked = false }
            lockSeen = now
        }
        return screenOff ? "screen_off" : locked ? "locked" : nil
    }

    @objc func appActivated(_ note: Notification) {
        report()
        if let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication {
            enforce(app)
        }
    }

    /// What is in front, also while nobody touches it: how long that has
    /// been comes along, and the daemon decides what it means (ADR 0055).
    func report() {
        guard client.connected else { return }
        let away = awayReason()
        let idle = idleSeconds()
        lastIdle = idle
        var shown: [String: Any] = [:]
        lastTitle = nil
        if let app = NSWorkspace.shared.frontmostApplication, let id = app.bundleIdentifier {
            shown = ["kind": "app", "platform_id": id, "name": AppCatalog.shared.name(id)]
            if wantsTitles, away == nil {
                lastTitle = WindowTitle.of(app)
                shown["title"] = lastTitle
            }
        }
        var params: [String: Any] = [
            "source": "macos", "kind": "app",
            "state": away != nil || idle >= afkAfter ? "afk" : "active",
            "idle_ms": Int(idle * 1000),
            "targets": shown.isEmpty ? [] : [shown],
        ]
        params["away"] = away
        let withWindows = !windowsOf.isEmpty && away == nil
        if withWindows { params["screens"] = Screens.now(windowsOf: windowsOf) }
        client.call("activity.report", params) { [weak self] r in
            guard let self = self, case .success(let v) = r, let o = v as? [String: Any] else { return }
            self.wantsTitles = o["titles"] as? Bool ?? false
            self.windowsOf = Set((o["windows_of"] as? [String] ?? []).map { $0.lowercased() })
            // Asked for just now.
            if !self.windowsOf.isEmpty && !withWindows && away == nil { self.report() }
        }
    }

    /// What nothing else says: someone is back, or another window or document
    /// in the same app is in front.
    func reportNews() {
        guard client.connected else { return }
        if lastIdle >= returnAfter && idleSeconds() < lastIdle { return report() }
        guard wantsTitles, !locked, !screenOff,
              let app = NSWorkspace.shared.frontmostApplication else { return }
        if WindowTitle.of(app) != lastTitle { report() }
    }

    // MARK: enforcer

    func enforceFrontmost() {
        if let app = NSWorkspace.shared.frontmostApplication { enforce(app) }
    }

    func appName(_ app: NSRunningApplication) -> String {
        app.localizedName ?? app.bundleIdentifier ?? "This app"
    }

    func enforce(_ app: NSRunningApplication) {
        guard client.connected || state.version > 0,
              let id = app.bundleIdentifier, !hardExempt.contains(id.lowercased()) else { return }
        switch state.level(forApp: id) {
        case .allow:
            break
        case .warn:
            if !warned.contains(id) {
                warned.insert(id)
                Toast.show(appName(app), "Close to its limit, or outside its time. Use it with intent.")
            }
        case .friction:
            friction(app, id: id)
        case .block:
            block(app, id: id)
        }
    }

    func block(_ app: NSRunningApplication, id: String) {
        app.hide()
        // An app that keeps coming back (or refuses to hide) is quit.
        var times = (reactivations[id] ?? []).filter { $0.timeIntervalSinceNow > -30 }
        times.append(Date())
        reactivations[id] = times
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            if app.isActive && !app.isHidden || times.count >= 4 { app.terminate() }
        }
        showBlock(appName(app), id: id)
    }

    func showBlock(_ name: String, id: String) {
        if let p = blockPanel, p.isVisible { return }
        let panel = NoticePanel(
            title: "\(name) is blocked",
            body: "Checking why…",
            buttons: [
                ("Emergency bypass…", { [weak self] in
                    self?.blockPanel?.close()
                    self?.startBypass(app: id, name: name)
                }),
                ("OK", { [weak self] in self?.blockPanel?.close() }),
            ])
        blockPanel = panel
        panel.show()
        explain(app: id) { text in panel.setBody(text) }
    }

    /// A pause: what it asks for comes from the core, and whether that was
    /// done right is decided there (ADR 0048).
    func friction(_ app: NSRunningApplication, id: String) {
        if let p = frictionPanel, p.isVisible { return }
        app.hide()
        let name = appName(app)
        let target: [String: Any] = ["kind": "app", "platform_id": id]
        var asks = "Take a moment to decide if you really want this."
        let panel = NoticePanel(
            title: "Pause before \(name)",
            body: asks,
            buttons: [
                ("Not now", { [weak self] in
                    self?.client.call("pause.leave", ["target": target]) { _ in }
                    self?.frictionPanel?.close()
                }),
                ("Continue", { [weak self] in
                    guard let self = self, let panel = self.frictionPanel else { return }
                    var params: [String: Any] = ["target": target]
                    if !panel.typed.isEmpty { params["answer"] = panel.typed }
                    self.client.call("pause.pass", params) { r in
                        switch r {
                        case .success(let v):
                            if let s = (v as? [String: Any])?["state"] as? [String: Any] { self.apply(DesiredState(json: s)) }
                            panel.close()
                            app.unhide()
                            app.activate()
                        case .failure(let e):
                            panel.setBody("\(asks)\n\n\(e.description)")
                        }
                    }
                }),
            ])
        panel.setEnabled(false, button: 1)
        frictionPanel = panel
        panel.show()
        client.call("explain", ["target": target]) { [weak self] r in
            var task: [String: Any] = [:]
            if case .success(let v) = r {
                let e = v as? [String: Any]
                task = e?["pause"] as? [String: Any] ?? [:]
                if let n = e?["turned_back"] as? Int, n > 0 {
                    asks += "\n\nYou turned back \(n == 1 ? "once" : "\(n) times") today."
                    panel.setBody(asks)
                }
            }
            let secs = task["secs"] as? Int ?? 0
            switch task["kind"] as? String {
            case "phrase":
                asks += "\n\nTo go on, type:\n“\(task["text"] as? String ?? "")”"
                panel.setBody(asks)
                panel.addInput { panel.setEnabled(!$0.isEmpty, button: 1) }
            case "scan":
                let label = task["label"] as? String ?? ""
                asks += "\n\nThis pause asks for a code\(label.isEmpty ? "" : " (\(label))"). It can only be scanned with the phone: here you wait instead."
                panel.setBody(asks)
                self?.countDown(panel, secs)
            default:
                self?.countDown(panel, secs)
            }
        }
    }

    private func countDown(_ panel: NoticePanel, _ seconds: Int) {
        var left = seconds
        let step = {
            panel.setTitle(left > 0 ? "Continue (\(left))" : "Continue", button: 1)
            panel.setEnabled(left <= 0, button: 1)
        }
        step()
        guard left > 0 else { return }
        Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { t in
            left -= 1
            step()
            if left <= 0 || !panel.isVisible { t.invalidate() }
        }
    }

    func explain(app id: String, _ done: @escaping (String) -> Void) {
        client.call("explain", ["target": ["kind": "app", "platform_id": id]]) { r in
            guard case .success(let v) = r, let o = v as? [String: Any] else {
                done("Blocked by your clockblock rules.")
                return
            }
            let because = o["because"] as? [[String: Any]] ?? []
            var lines: [String] = because.map { b in
                let name = b["name"] as? String ?? "a rule"
                let d = b["detail"] as? [String: Any] ?? [:]
                switch d["kind"] as? String {
                case "budget":
                    let resets = d["resets_in_secs"] as? Int ?? 0
                    let limit = d["limit"] as? String ?? ""
                    if d["window"] as? String == "visit" {
                        return "\(name): \(limit) each time you open it. Open it again in a few minutes."
                    }
                    // "4 videos of 5 videos" says it twice.
                    let used = (d["used"] as? String ?? "").split(separator: " ").first ?? ""
                    return "\(name): \(used) of \(limit) used. Resets in \(dur(resets))."
                case "focus":
                    return "\(name): only the apps and sites you chose work now."
                default:
                    return "\(name)."
                }
            }
            if let t = o["test"] as? [String: Any] {
                lines.insert("Test block: ends in \(leftText(t["left_secs"] as? Int ?? 0)). End it from the control center or with clockblockctl test --end.", at: 0)
            }
            if lines.isEmpty { lines = ["Blocked by your clockblock rules."] }
            done(lines.joined(separator: "\n"))
        }
    }

    // MARK: actions

    func startBypass(app id: String?, name: String?) {
        let settingsMin = 10
        let scope = name.map { "\($0) will be allowed for the time you choose." }
            ?? "Everything will be allowed for the time you choose."
        guard let (reason, duration) = askBypass(scopeText: scope, minReason: settingsMin) else { return }
        var params: [String: Any] = ["reason": reason, "duration": duration]
        if let id = id { params["targets"] = [["kind": "app", "platform_id": id]] }
        client.call("bypass.start", params) { [weak self] r in
            switch r {
            case .success:
                if let id = id {
                    NSWorkspace.shared.runningApplications
                        .first { $0.bundleIdentifier == id }?.unhide()
                }
            case .failure(let e):
                showError("Bypass not started", e.description)
            }
            self?.refreshStatus()
        }
    }

    @objc func bypassAll() { startBypass(app: nil, name: nil) }

    @objc func endBypass() {
        client.call("bypass.end") { [weak self] _ in self?.refreshStatus() }
    }

    @objc func editRules() {
        if FileManager.default.fileExists(atPath: rulesFile.path) {
            openInEditor()
            return
        }
        client.call("bundle.export") { [weak self] r in
            guard case .success(let v) = r, let text = (v as? [String: Any])?["text"] as? String else {
                showError("Cannot read the rules", "Is clockblockd running?")
                return
            }
            let header = "# clockblock rules. Save, then use \"Apply rules file\" in the menu.\n"
                + "# Stricter changes apply now; looser ones wait 24 h.\n"
            try? (header + text).write(to: rulesFile, atomically: true, encoding: .utf8)
            self?.openInEditor()
        }
    }

    func openInEditor() {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        p.arguments = ["-t", rulesFile.path]
        try? p.run()
    }

    @objc func applyRules() {
        guard let text = try? String(contentsOf: rulesFile, encoding: .utf8) else {
            showError("No rules file", "Use \"Edit rules…\" first (\(rulesFile.path)).")
            return
        }
        client.call("bundle.apply", ["text": text]) { [weak self] r in
            switch r {
            case .failure(let e):
                showError("Rules not applied", e.description)
            case .success(let v):
                let o = v as? [String: Any] ?? [:]
                let applied = (o["applied"] as? [[String: Any]] ?? []).compactMap { $0["summary"] as? String }
                let pending = (o["pending"] as? [[String: Any]] ?? []).map {
                    "\($0["summary"] as? String ?? "") — in \(dur($0["effective_in_secs"] as? Int ?? 0))"
                }
                var msg = applied.isEmpty ? "Nothing applied now." : "Applied now:\n" + applied.joined(separator: "\n")
                if !pending.isEmpty { msg += "\n\nWaiting:\n" + pending.joined(separator: "\n") }
                let a = NSAlert()
                a.messageText = "Rules file applied"
                a.informativeText = msg
                NSApp.activate(ignoringOtherApps: true)
                a.runModal()
            }
            self?.refreshStatus()
        }
    }

    @objc func cancelPending(_ sender: NSMenuItem) {
        guard let id = sender.representedObject as? Int else { return }
        guard confirm("Withdraw this change?", sender.title, ok: "Withdraw") else { return }
        client.call("pending.cancel", ["id": id]) { [weak self] _ in self?.refreshStatus() }
    }

    @objc func openLog() {
        let dir = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/clockblock/logs")
        NSWorkspace.shared.open(dir)
    }

    // MARK: menu

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        func info(_ t: String) {
            let i = NSMenuItem(title: t, action: nil, keyEquivalent: "")
            i.isEnabled = false
            menu.addItem(i)
        }
        func action(_ t: String, _ sel: Selector) {
            let i = NSMenuItem(title: t, action: sel, keyEquivalent: "")
            i.target = self
            menu.addItem(i)
        }
        guard client.connected else {
            info("clockblockd is not running")
            info("Start it: clockblockctl install")
            return
        }
        let open = NSMenuItem(title: "Open Clockblock…", action: #selector(openControlCenter), keyEquivalent: "o")
        open.target = self
        menu.addItem(open)
        menu.addItem(.separator())
        if state.defaultLevel != .allow { info("Focus mode on") }
        let budgets = status["budgets"] as? [[String: Any]] ?? []
        for b in budgets {
            let used = b["used_secs"] as? Int ?? 0, limit = b["limit_secs"] as? Int ?? 0
            let name = b["name"] as? String ?? ""
            let dot = b["counting"] as? Bool == true ? "● " : ""
            if let v = b["videos"] as? [String: Any] {
                info("\(dot)\(name): \(v["used"] as? Int ?? 0) of \(v["limit"] as? Int ?? 0) videos")
            } else {
                info("\(dot)\(name): \(dur(used)) of \(dur(limit))")
            }
        }
        for a in status["active"] as? [[String: Any]] ?? [] {
            info("\(a["name"] as? String ?? ""): \(Level(json: a["level"]).label)")
        }
        if budgets.isEmpty && (status["active"] as? [Any] ?? []).isEmpty { info("No rules yet") }
        menu.addItem(.separator())
        if let b = status["bypass"] as? [String: Any] {
            info("Bypass: \(dur(b["left_secs"] as? Int ?? 0)) left")
            action("End bypass", #selector(endBypass))
        } else {
            action("Emergency bypass…", #selector(bypassAll))
        }
        menu.addItem(.separator())
        action("Screen Time", #selector(openScreenTime))
        action("Rules", #selector(openRules))
        let pending = status["pending"] as? [[String: Any]] ?? []
        if !pending.isEmpty {
            let sub = NSMenu()
            for p in pending {
                let i = NSMenuItem(
                    title: "\(p["summary"] as? String ?? "") — in \(dur(p["effective_in_secs"] as? Int ?? 0))",
                    action: #selector(cancelPending(_:)), keyEquivalent: "")
                i.target = self
                i.representedObject = p["id"] as? Int
                sub.addItem(i)
            }
            sub.addItem(.separator())
            let all = NSMenuItem(title: "Show all changes…", action: #selector(openChanges), keyEquivalent: "")
            all.target = self
            sub.addItem(all)
            let item = NSMenuItem(title: "Waiting changes (\(pending.count))", action: nil, keyEquivalent: "")
            item.submenu = sub
            menu.addItem(item)
        }
        menu.addItem(.separator())
        let file = NSMenu()
        for (t, sel) in [("Edit rules file…", #selector(editRules)), ("Apply rules file", #selector(applyRules)),
                         ("Open logs", #selector(openLog))] {
            let i = NSMenuItem(title: t, action: sel, keyEquivalent: "")
            i.target = self
            file.addItem(i)
        }
        let fileItem = NSMenuItem(title: "Advanced", action: nil, keyEquivalent: "")
        fileItem.submenu = file
        menu.addItem(fileItem)
    }
}

let app = NSApplication.shared
let helper = Helper()
app.delegate = helper
app.setActivationPolicy(.accessory)
app.run()
