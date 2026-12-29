// The control center window: screen time, budgets, and every rule,
// category and setting, editable in place. It edits a draft of the
// desired bundle and saves it through the daemon like `clockblockctl apply`:
// stricter changes apply at once, looser ones wait (shown before saving).

import AppKit
import SwiftUI

enum Pane: String, CaseIterable, Identifiable, Hashable {
    case today, timeline, screenTime, rules, categories, changes, settings
    var id: String { rawValue }
    var title: String {
        switch self {
        case .today: return "Today"
        case .timeline: return "Timeline"
        case .screenTime: return "Screen Time"
        case .rules: return "Rules"
        case .categories: return "Categories"
        case .changes: return "Changes"
        case .settings: return "Settings"
        }
    }
    var icon: String {
        switch self {
        case .today: return "sun.max"
        case .timeline: return "calendar.day.timeline.left"
        case .screenTime: return "chart.bar.xaxis"
        case .rules: return "list.bullet.rectangle"
        case .categories: return "square.grid.2x2"
        case .changes: return "clock.arrow.circlepath"
        case .settings: return "gearshape"
        }
    }
}

enum Span: String, CaseIterable, Identifiable {
    case day = "Day", week = "Week", month = "Month"
    var id: String { rawValue }
    var days: Int {
        switch self {
        case .day: return 1
        case .week: return 7
        case .month: return 30
        }
    }
}

/// What saving would do, from a dry run.
struct ReviewReport: Identifiable {
    enum Source { case draft, text(String) }
    let id = UUID()
    var source: Source
    var applied: [JSON]
    var waiting: [JSON]
    var withdrawn: [String]
    var isEmpty: Bool { applied.isEmpty && waiting.isEmpty && withdrawn.isEmpty }
}

let weekdays = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]

final class ControlCenter: ObservableObject {
    let client: DaemonClient

    @Published var pane: Pane? = .today
    @Published var connected = false
    @Published var status: JSON = .null
    @Published var current: JSON = .null
    /// Current state plus waiting changes: what the owner asked for.
    @Published var desired: JSON = .null
    @Published var draft: JSON = .null
    @Published var presets: [JSON] = []
    @Published var history: [JSON] = []
    @Published var screen: JSON = .null
    @Published var todayScreen: JSON = .null
    @Published var span: Span = .day { didSet { refreshScreen() } }
    /// Last day of the shown range; nil = today.
    @Published var endDay: Int? { didSet { refreshScreen() } }
    /// `timeline.get` (ADR 0043).
    @Published var timeline: JSON = .null
    @Published var timelineSettings: JSON = .null
    /// The day shown; nil = today.
    @Published var timelineDay: Int? { didSet { refreshTimeline() } }
    /// Also visits under a minute.
    @Published var timelineShort = false { didSet { refreshTimeline() } }
    /// Whose timeline and Screen Time: `all`, `this` or another device's id.
    @Published var timelineDevice = "all" {
        didSet {
            refreshTimeline()
            refreshScreen()
        }
    }
    /// `history.status`: whether the devices share their timelines.
    @Published var sharing: JSON = .null
    @Published var sharingBusy = false
    @Published var selectedRule: String?
    @Published var selectedCategory: String?
    @Published var review: ReviewReport?
    @Published var errorMessage: String?
    @Published var saving = false
    @Published var showBypass = false
    @Published var showTest = false
    @Published var showRaw = false
    /// `dev.get`: whether this build has dev mode (ADR 0036).
    @Published var devAvailable = false

    /// Apps that report results, or ask to (ADR 0046).
    @Published var progressApps: [JSON] = []

    init(client: DaemonClient) {
        self.client = client
    }

    var dirty: Bool { !draft.isNull && draft != desired }
    var devOn: Bool { status["dev_mode"].bool == true }
    var pending: [JSON] { status["pending"].array }
    var today: Int? { todayScreen["today"].int ?? screen["today"].int }

    // MARK: loading

    func refreshAll() {
        connected = client.connected
        refreshStatus()
        refreshBundle()
        refreshHistory()
        refreshScreen()
        refreshTimelineSettings()
        refreshSharing()
        refreshProgress()
        client.call("dev.get") { [weak self] r in
            if case .success(let v) = r { self?.devAvailable = JSON(v)["available"].bool == true }
        }
        if presets.isEmpty {
            client.call("presets.list") { [weak self] r in
                if case .success(let v) = r { self?.presets = JSON(v).array }
            }
        }
    }

    /// Cheap, every few seconds while the window is open.
    func refreshLive() {
        connected = client.connected
        refreshStatus()
        client.call("screentime.get", ["days": 1, "device": "all"]) { [weak self] r in
            guard case .success(let v) = r else { return }
            let j = JSON(v)
            self?.learnNames(j)
            self?.todayScreen = j
        }
        if endDay == nil { refreshScreen() }
        refreshSharing()
        if pane == .timeline && timelineDay == nil { refreshTimeline() }
    }

    func refreshStatus() {
        client.call("status") { [weak self] r in
            if case .success(let v) = r { self?.status = JSON(v) }
        }
    }

    func refreshProgress() {
        client.call("progress.list") { [weak self] r in
            if case .success(let v) = r { self?.progressApps = JSON(v).array }
        }
    }

    func progressName(_ source: String) -> String {
        progressApps.first { $0["source"].string == source }?["name"].string ?? source
    }

    /// `progress.approve` or `progress.remove`.
    func progress(_ method: String, _ source: String) {
        client.call(method, ["source": source]) { [weak self] r in
            if case .failure(let e) = r { self?.errorMessage = e.description }
            self?.refreshProgress()
        }
    }

    func refreshBundle(force: Bool = false) {
        client.call("bundle.get") { [weak self] r in
            guard let self = self, case .success(let v) = r else { return }
            let j = JSON(v)
            let keepDraft = self.dirty && !force
            self.current = j["current"]
            self.desired = j["desired"]
            if !keepDraft { self.draft = self.desired }
        }
    }

    func refreshHistory() {
        client.call("history.list", ["limit": 300]) { [weak self] r in
            if case .success(let v) = r { self?.history = JSON(v).array }
        }
    }

    func refreshScreen() {
        var params: [String: Any] = ["days": span.days, "device": timelineDevice]
        if let end = endDay { params["to"] = end }
        client.call("screentime.get", params) { [weak self] r in
            guard let self = self else { return }
            switch r {
            case .success(let v):
                let j = JSON(v)
                self.learnNames(j)
                self.screen = j
            case .failure: self.deviceGone()
            }
        }
    }

    private func learnNames(_ j: JSON) {
        for id in j["names"].keys { AppCatalog.shared.told[id] = j["names"][id].string }
    }

    /// The device chosen left the server, or its history was deleted.
    private func deviceGone() {
        if timelineDevice != "all" { timelineDevice = "all" }
    }

    func refreshTimeline() {
        var params: [String: Any] = ["min_secs": timelineShort ? 0 : 60, "device": timelineDevice]
        if let day = timelineDay { params["day"] = day }
        client.call("timeline.get", params) { [weak self] r in
            guard let self = self else { return }
            switch r {
            case .success(let v):
                let t = JSON(v)
                self.learnNames(t)
                self.timeline = t
            case .failure: self.deviceGone()
            }
        }
    }

    /// The timeline or Screen Time, opened: with what the other devices did
    /// up to now.
    func openTimeline() {
        refreshTimeline()
        refreshScreen()
        guard sharing["sharing"].bool == true else { return }
        client.call("history.sync") { [weak self] _ in
            self?.refreshTimeline()
            self?.refreshScreen()
            self?.refreshSharing()
        }
    }

    func refreshSharing() {
        client.call("history.status") { [weak self] r in
            if case .success(let v) = r { self?.sharing = JSON(v) }
        }
    }

    /// For the whole account: what the server keeps (ADR 0043).
    func configureSharing(_ params: [String: Any]) {
        sharingBusy = true
        client.call("history.configure", params) { [weak self] r in
            self?.sharingBusy = false
            switch r {
            case .success(let v):
                self?.sharing = JSON(v)
                self?.openTimeline()
            case .failure(let e): self?.errorMessage = e.description
            }
        }
    }

    /// Deleting reaches further than this Mac.
    var historyElsewhere: Bool { sharing["sharing"].bool == true || !sharing["devices"].array.isEmpty }

    func refreshTimelineSettings() {
        client.call("timeline.settings") { [weak self] r in
            if case .success(let v) = r { self?.timelineSettings = JSON(v) }
        }
    }

    /// At once: what this Mac keeps is no rule.
    func configureTimeline(_ params: [String: Any]) {
        client.call("timeline.configure", params) { [weak self] r in
            switch r {
            case .success(let v): self?.timelineSettings = JSON(v)
            case .failure(let e): self?.errorMessage = e.description
            }
            self?.refreshTimeline()
        }
    }

    func deleteTimeline(_ params: [String: Any]) {
        client.call("timeline.delete", params) { [weak self] r in
            if case .failure(let e) = r { self?.errorMessage = e.description }
            self?.refreshTimeline()
            self?.refreshTimelineSettings()
        }
    }

    func daemonNotification(_ method: String) {
        switch method {
        case "state.changed", "notice", "rules.changed":
            refreshStatus()
            refreshBundle()
            refreshHistory()
            refreshProgress()
        default:
            break
        }
    }

    // MARK: saving

    func startReview() {
        preview(["bundle": draft.any], source: .draft)
    }

    func importFile(_ text: String) {
        preview(["text": text], source: .text(text))
    }

    private func preview(_ params: [String: Any], source: ReviewReport.Source) {
        client.call("bundle.preview", params) { [weak self] r in
            guard let self = self else { return }
            switch r {
            case .failure(let e):
                self.errorMessage = e.description
            case .success(let v):
                let rep = JSON(v)
                // Waiting changes that were already waiting keep their due time.
                let known = Set(self.pending.map { "\($0["item"].string ?? "")@\($0["effective_ms"].int ?? 0)" })
                let waiting = rep["pending"].array.filter {
                    !known.contains("\($0["item"].string ?? "")@\($0["effective_ms"].int ?? 0)")
                }
                self.review = ReviewReport(
                    source: source, applied: rep["applied"].array, waiting: waiting,
                    withdrawn: rep["withdrawn"].array.compactMap { $0.string })
            }
        }
    }

    func save(_ report: ReviewReport) {
        saving = true
        let params: [String: Any]
        switch report.source {
        case .draft: params = ["bundle": draft.any]
        case .text(let t): params = ["text": t]
        }
        client.call("bundle.apply", params) { [weak self] r in
            guard let self = self else { return }
            self.saving = false
            switch r {
            case .failure(let e):
                self.errorMessage = e.description
            case .success:
                self.review = nil
                self.refreshBundle(force: true)
                self.refreshStatus()
                self.refreshHistory()
            }
        }
    }

    func discard() {
        draft = desired
    }

    func cancelPending(_ id: Int) {
        client.call("pending.cancel", ["id": id]) { [weak self] r in
            if case .failure(let e) = r { self?.errorMessage = e.description }
            self?.refreshAll()
        }
    }

    // MARK: dev mode (ADR 0036)

    func setDev(_ on: Bool) {
        client.call("dev.set", ["on": on]) { [weak self] r in
            if case .failure(let e) = r { self?.errorMessage = e.description }
            self?.refreshAll()
        }
    }

    func applyPending(_ id: Int) {
        client.call("pending.apply", ["id": id]) { [weak self] r in
            if case .failure(let e) = r { self?.errorMessage = e.description }
            self?.refreshBundle(force: !(self?.dirty ?? false))
            self?.refreshAll()
        }
    }

    /// All budgets, or the one `rule` names, back to zero for their current window.
    func resetUsage(rule: String? = nil) {
        client.call("usage.reset", rule.map { ["rule": $0] } ?? [:]) { [weak self] r in
            if case .failure(let e) = r { self?.errorMessage = e.description }
            self?.refreshStatus()
        }
    }

    /// The desired state and status as pretty JSON, to debug enforcement.
    func rawState(_ done: @escaping (String) -> Void) {
        client.call("state.get") { [weak self] a in
            self?.client.call("status") { b in
                func text(_ r: Result<Any, RPCError>) -> String {
                    switch r {
                    case .success(let v):
                        let d = (try? JSONSerialization.data(withJSONObject: v, options: [.prettyPrinted, .sortedKeys])) ?? Data()
                        return String(data: d, encoding: .utf8) ?? ""
                    case .failure(let e): return e.description
                    }
                }
                done("// state.get\n" + text(a) + "\n\n// status\n" + text(b))
            }
        }
    }

    func startBypass(reason: String, minutes: Int, done: @escaping (String?) -> Void) {
        client.call("bypass.start", ["reason": reason, "duration": "\(minutes)m"]) { [weak self] r in
            switch r {
            case .failure(let e): done(e.description)
            case .success: done(nil)
            }
            self?.refreshStatus()
        }
    }

    func endBypass() {
        client.call("bypass.end") { [weak self] _ in self?.refreshStatus() }
    }

    /// Test blocking (ADR 0034). `refs` are rule-style (`{app: id}`,
    /// `{domain: host}`); the core wants its own targets.
    func startTest(_ refs: [JSON], level: Any, minutes: Int, done: @escaping (String?) -> Void) {
        let targets: [[String: Any]] = refs.compactMap { r in
            if let id = r["app"].string { return ["kind": "app", "platform_id": id] }
            if let h = r["domain"].string { return ["kind": "domain", "host": h] }
            return nil
        }
        client.call("test.start", ["targets": targets, "level": level, "duration": "\(minutes)m"]) { [weak self] r in
            switch r {
            case .failure(let e): done(e.description)
            case .success: done(nil)
            }
            self?.refreshStatus()
        }
    }

    func endTest() {
        client.call("test.end") { [weak self] _ in self?.refreshStatus() }
    }

    func export(_ done: @escaping (String?) -> Void) {
        client.call("bundle.export") { r in
            if case .success(let v) = r { done(JSON(v)["text"].string) } else { done(nil) }
        }
    }

    // MARK: draft: rules

    var ruleIds: [String] { draft["rules"].array.compactMap { $0["id"].string } }

    func rule(_ id: String) -> JSON {
        draft["rules"].array.first { $0["id"].string == id } ?? .null
    }

    func ruleBinding(_ id: String) -> Binding<JSON> {
        Binding(get: { self.rule(id) }, set: { new in
            var list = self.draft["rules"].array
            if let i = list.firstIndex(where: { $0["id"].string == id }) {
                list[i] = new
                self.draft["rules"] = .array(list)
            }
        })
    }

    func ruleName(_ id: String) -> String {
        let r = rule(id)
        let n = r["name"].string ?? ""
        return n.isEmpty ? id : n
    }

    /// The budgets of time: what can be earned on (ADR 0046).
    var budgetIds: [String] {
        ruleIds.filter { rule($0)["type"].string == "budget" && videosOf(rule($0)["spec"]["limit"].string) == nil }
    }

    func budgetName(_ id: String?) -> String {
        id.flatMap { budgetIds.contains($0) ? ruleName($0) : nil } ?? "no budget"
    }

    func addRule(_ type: String, target: JSON? = nil) {
        let id = newRuleId(type)
        let targets: JSON = target.map { .array([$0]) } ?? .array([])
        let workdays: JSON = ["mon", "tue", "wed", "thu", "fri"]
        var spec: JSON
        var name: String
        switch type {
        case "schedule":
            name = "New schedule"
            spec = ["targets": targets, "level": "block",
                    "when": [["days": workdays, "start": "09:00", "end": "17:00"]]]
        case "focus":
            name = "New focus"
            spec = ["allow_only": targets, "level": "block",
                    "when": [["days": workdays, "start": "09:00", "end": "12:00"]]]
        case "exception":
            name = "New exception"
            spec = ["targets": targets, "level": "allow"]
        case "earning":
            name = "New earning"
            spec = ["targets": targets, "budget": .string(budgetIds.first ?? ""),
                    "every": "10m", "gives": "5m", "at_most": "30m"]
        default:
            name = "New budget"
            spec = ["targets": targets, "limit": "1h", "window": "day", "levels": "default"]
        }
        if let t = target { name = "\(ruleTitle(type)): \(targetLabel(t))" }
        let rule: JSON = ["id": .string(id), "name": .string(name), "enabled": true,
                          "type": .string(type), "schema_version": 1, "spec": spec]
        draft["rules"] = .array(draft["rules"].array + [rule])
        selectedRule = id
        pane = .rules
    }

    func deleteRule(_ id: String) {
        draft["rules"] = .array(draft["rules"].array.filter { $0["id"].string != id })
        if selectedRule == id { selectedRule = nil }
    }

    func moveRules(from: IndexSet, to: Int) {
        var list = draft["rules"].array
        list.move(fromOffsets: from, toOffset: to)
        draft["rules"] = .array(list)
    }

    // MARK: draft: categories

    var categoryIds: [String] { draft["categories"].array.compactMap { $0["id"].string } }

    func category(_ id: String) -> JSON {
        draft["categories"].array.first { $0["id"].string == id } ?? .null
    }

    func categoryBinding(_ id: String) -> Binding<JSON> {
        Binding(get: { self.category(id) }, set: { new in
            var list = self.draft["categories"].array
            if let i = list.firstIndex(where: { $0["id"].string == id }) {
                list[i] = new
                self.draft["categories"] = .array(list)
            }
        })
    }

    func categoryName(_ id: String) -> String {
        let c = category(id)
        if let n = c["name"].string, !n.isEmpty { return n }
        if let t = template(c["template"].string ?? c["preset"].string) { return t["name"].string ?? id }
        return id
    }

    // MARK: draft: templates and includes (ADR 0035)

    func template(_ id: String?) -> JSON? {
        guard let id = id else { return nil }
        return presets.first { $0["preset"].string == id }
    }

    /// Templates pickers offer: the latest version of each.
    var offeredTemplates: [JSON] { presets.filter { $0["superseded"].bool != true } }

    /// Templates for menus, grouped: topics first, then each service.
    var templateGroups: [(name: String, templates: [JSON])] {
        var order: [String] = []
        var by: [String: [JSON]] = [:]
        for p in offeredTemplates {
            let g = p["group"].string ?? "Topics"
            if by[g] == nil { order.append(g) }
            by[g, default: []].append(p)
        }
        return order.map { ($0, by[$0] ?? []) }
    }

    /// A new category, copied from a template if one is given.
    @discardableResult
    func addCategory(name: String, template id: String?, open: Bool = true) -> String {
        let cid = uniqueId(slug(name.isEmpty ? "category" : name), taken: Set(categoryIds))
        var c: JSON = ["id": .string(cid), "matchers": []]
        if !name.isEmpty { c["name"] = .string(name) }
        if let t = template(id) {
            c["template"] = t["preset"]
            c["matchers"] = t["matchers"]
            if !t["excludes"].array.isEmpty { c["excludes"] = t["excludes"] }
        }
        draft["categories"] = .array(draft["categories"].array + [c])
        if open {
            selectedCategory = cid
            pane = .categories
        }
        return cid
    }

    /// The draft category copied from this template, if there is one.
    func category(fromTemplate id: String) -> String? {
        draft["categories"].array.first { $0["template"].string == id }?["id"].string
    }

    /// Adds a template's matchers and excludes to a category, skipping what
    /// it already has.
    func merge(template t: JSON, into id: String) {
        let b = categoryBinding(id)
        var c = b.wrappedValue
        for key in ["matchers", "excludes"] {
            var list = c[key].array
            for m in t[key].array where !list.contains(m) { list.append(m) }
            if !list.isEmpty { c[key] = .array(list) }
        }
        if c["template"].isNull && c["matchers"].array.count == t["matchers"].array.count {
            c["template"] = t["preset"]
        }
        b.wrappedValue = c
    }

    /// `id` and every category it includes, directly or not.
    func closure(_ id: String) -> Set<String> {
        var seen: Set<String> = []
        var todo = [id]
        while let i = todo.popLast() {
            guard seen.insert(i).inserted else { continue }
            todo += category(i)["includes"].array.compactMap { $0.string }
        }
        return seen
    }

    /// Categories `id` can include: not itself, nor one that already
    /// contains it (that would loop).
    func includable(by id: String) -> [String] {
        let have = Set(category(id)["includes"].array.compactMap { $0.string })
        return categoryIds.filter { $0 != id && !have.contains($0) && !closure($0).contains(id) }
    }

    /// Asks the core which service templates contain a target (`{app}` or
    /// `{domain}`); calls back with none when it can't answer.
    func suggest(_ targets: [JSON], _ done: @escaping ([JSON]) -> Void) {
        client.call("presets.suggest", ["targets": targets.map(\.any)]) { r in
            if case .success(let v) = r { done(JSON(v).array) } else { done([]) }
        }
    }

    /// Names of the draft's categories that list this app themselves.
    func categoriesListing(app id: String) -> [String] {
        categoryIds.filter { cid in
            category(cid)["matchers"].array.contains {
                $0["kind"].string == "app_id" && $0["pattern"].string?.lowercased() == id.lowercased()
            }
        }.map { categoryName($0) }
    }

    /// "Instagram Lite, instagram.com and 2 more": what a template has
    /// besides `except` (matchers).
    func templateSummary(_ t: JSON, except: [JSON] = []) -> String {
        let names = t["matchers"].array.filter { !except.contains($0) }.map { m -> String in
            let p = m["pattern"].string ?? ""
            return m["kind"].string == "app_id" ? AppCatalog.shared.name(p) : p
        }
        if names.count <= 3 { return names.formatted(.list(type: .and)) }
        return names.prefix(2).joined(separator: ", ") + " and \(names.count - 2) more"
    }

    func deleteCategory(_ id: String) {
        draft["categories"] = .array(draft["categories"].array.filter { $0["id"].string != id })
        if selectedCategory == id { selectedCategory = nil }
    }

    /// Adds an app or site to a category (from the screen time lists).
    func add(_ target: JSON, toCategory id: String) {
        let matcher: JSON
        if let app = target["app"].string {
            matcher = ["kind": "app_id", "pattern": .string(app)]
        } else if let host = target["domain"].string {
            matcher = ["kind": "domain", "pattern": .string(host)]
        } else { return }
        let binding = categoryBinding(id)
        var c = binding.wrappedValue
        if !c["matchers"].array.contains(matcher) {
            c["matchers"] = .array(c["matchers"].array + [matcher])
            binding.wrappedValue = c
        }
    }

    /// The draft's category that lists this app or site itself, if any.
    func category(listing target: JSON) -> String? {
        categoryIds.first { category($0)["matchers"].array.contains { names($0, target) } }
    }

    /// Makes `id` the one category that lists an app or site, or none.
    func sort(_ target: JSON, into id: String?) {
        for other in categoryIds where other != id {
            let binding = categoryBinding(other)
            var c = binding.wrappedValue
            let rest = c["matchers"].array.filter { !names($0, target) }
            if rest.count < c["matchers"].array.count {
                c["matchers"] = .array(rest)
                binding.wrappedValue = c
            }
        }
        if let id { add(target, toCategory: id) }
    }

    private func names(_ matcher: JSON, _ target: JSON) -> Bool {
        let id = matcher["kind"].string == "app_id" ? target["app"].string : target["domain"].string
        return id != nil && matcher["pattern"].string?.lowercased() == id?.lowercased()
    }

    /// Rules whose targets name this category.
    func rulesUsing(category id: String) -> [String] {
        draft["rules"].array.filter { r in
            (r["spec"]["targets"].array + r["spec"]["allow_only"].array).contains { $0["category"].string == id }
        }.compactMap { $0["id"].string }
    }

    // MARK: helpers

    /// "“Video, 1 h a day” changed (looser)" from an engine change summary.
    func describeChange(_ j: JSON) -> String {
        let summary = j["summary"].string ?? ""
        let parts = (j["item"].string ?? "").split(separator: " ", maxSplits: 1).map(String.init)
        guard parts.count == 2 else { return summary }
        let (kind, id) = (parts[0], parts[1])
        let named: (String, String) -> String = { list, id in
            for b in [self.draft, self.desired, self.current] {
                if let x = b[list].array.first(where: { $0["id"].string == id }),
                   let n = x["name"].string, !n.isEmpty { return n }
            }
            return list == "categories" ? self.categoryName(id) : id
        }
        let what: String
        switch kind {
        case "rule": what = "Rule “\(named("rules", id))”"
        case "category": what = "Category “\(named("categories", id))”"
        default: what = "Settings"
        }
        let verb = summary.hasPrefix("add") ? "added" : summary.hasPrefix("remove") ? "removed" : "changed"
        let dir = summary.hasSuffix("(tighten)") ? " (stricter)"
            : summary.hasSuffix("(loosen)") ? " (looser)" : summary.hasSuffix("(no effect)") ? " (no effect on limits)" : ""
        return "\(what) \(verb)\(dir)"
    }

    func pending(kind: String, id: String) -> JSON? {
        pending.first { $0["item"].string == "\(kind) \(id)" }
    }

    func budget(_ ruleId: String) -> JSON? {
        status["budgets"].array.first { $0["rule"].string == ruleId }
    }

    func targetLabel(_ t: JSON) -> String {
        if let c = t["category"].string { return categoryName(c) }
        if let a = t["app"].string { return AppCatalog.shared.name(a) }
        if let d = t["domain"].string { return d }
        return "?"
    }

    /// `budget-k7mq2x`: the random part keeps rules made apart, on two
    /// devices of one account, from sharing an id; a merge would otherwise
    /// take one for a change of the other (ADR 0039).
    private func newRuleId(_ type: String) -> String {
        let alphabet = Array("abcdefghijkmnpqrstuvwxyz23456789")
        let suffix = String((0..<6).map { _ in alphabet.randomElement()! })
        return uniqueId("\(type)-\(suffix)", taken: Set(ruleIds))
    }

    private func uniqueId(_ base: String, taken: Set<String>) -> String {
        var n = 1
        var id = base
        while taken.contains(id) {
            n += 1
            id = "\(base)-\(n)"
        }
        return id
    }
}

func slug(_ s: String) -> String {
    let folded = s.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: nil).lowercased()
    var out = ""
    for c in folded.unicodeScalars {
        if CharacterSet.alphanumerics.contains(c) && c.isASCII { out.unicodeScalars.append(c) }
        else if !out.hasSuffix("-") { out.append("-") }
    }
    let trimmed = out.trimmingCharacters(in: CharacterSet(charactersIn: "-"))
    return String(trimmed.prefix(40)).isEmpty ? "item" : String(trimmed.prefix(40))
}

func dateText(ms: Int) -> String {
    Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .abbreviated, time: .shortened)
}

// MARK: window

final class ControlCenterWindow: NSObject, NSWindowDelegate {
    let model: ControlCenter
    private var window: NSWindow?
    private var timer: Timer?

    init(model: ControlCenter) {
        self.model = model
    }

    var isVisible: Bool { window?.isVisible == true }

    func show(_ pane: Pane? = nil) {
        if window == nil {
            let host = NSHostingController(rootView: RootView().environmentObject(model))
            let w = NSWindow(contentViewController: host)
            w.title = "Clockblock"
            w.styleMask = [.titled, .closable, .miniaturizable, .resizable]
            w.setContentSize(NSSize(width: 1040, height: 700))
            w.isReleasedWhenClosed = false
            w.delegate = self
            w.center()
            w.setFrameAutosaveName("ControlCenter")
            window = w
        }
        if let p = pane { model.pane = p }
        NSApp.setActivationPolicy(.regular)
        model.refreshAll()
        model.refreshLive()
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in
            self?.model.refreshLive()
        }
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func windowWillClose(_ notification: Notification) {
        timer?.invalidate()
        timer = nil
        NSApp.setActivationPolicy(.accessory)
    }
}

/// App and Edit menus, so text fields get copy/paste and ⌘W closes.
func installMainMenu() {
    let main = NSMenu()
    let appItem = NSMenuItem()
    let appMenu = NSMenu()
    appMenu.addItem(withTitle: "Hide Clockblock", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
    appMenu.addItem(.separator())
    appMenu.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
    appItem.submenu = appMenu
    main.addItem(appItem)

    let editItem = NSMenuItem()
    let edit = NSMenu(title: "Edit")
    edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
    edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
    edit.addItem(.separator())
    edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
    edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
    edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
    edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
    editItem.submenu = edit
    main.addItem(editItem)
    NSApp.mainMenu = main
}
