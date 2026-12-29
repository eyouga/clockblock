// Building blocks shared by the control center's editors.

import AppKit
import SwiftUI

extension Binding where Value == JSON {
    func field(_ key: String) -> Binding<JSON> {
        Binding<JSON>(get: { wrappedValue[key] }, set: { wrappedValue[key] = $0 })
    }

    func text(_ key: String, default d: String = "") -> Binding<String> {
        Binding<String>(get: { wrappedValue[key].string ?? d }, set: { wrappedValue[key] = .string($0) })
    }

    func flag(_ key: String, default d: Bool) -> Binding<Bool> {
        Binding<Bool>(get: { wrappedValue[key].bool ?? d }, set: { wrappedValue[key] = .bool($0) })
    }

    func number(_ key: String, default d: Int) -> Binding<Int> {
        Binding<Int>(get: { wrappedValue[key].int ?? d }, set: { wrappedValue[key] = .int($0) })
    }

    /// A duration field ("1h30m") as seconds.
    func seconds(_ key: String, default d: Int) -> Binding<Int> {
        Binding<Int>(get: { parseDuration(wrappedValue[key].string ?? "") ?? d },
                     set: { wrappedValue[key] = .string(durationText($0)) })
    }

    /// "HH:MM" as a Date today, for DatePicker.
    func time(_ key: String, default d: String) -> Binding<Date> {
        Binding<Date>(get: {
            let parts = (wrappedValue[key].string ?? d).split(separator: ":").compactMap { Int($0) }
            return Calendar.current.date(bySettingHour: parts.first ?? 0, minute: parts.count > 1 ? parts[1] : 0,
                                         second: 0, of: Date()) ?? Date()
        }, set: { date in
            let c = Calendar.current.dateComponents([.hour, .minute], from: date)
            wrappedValue[key] = .string(String(format: "%02d:%02d", c.hour ?? 0, c.minute ?? 0))
        })
    }
}

// MARK: targets

struct TargetView: View {
    @EnvironmentObject var m: ControlCenter
    let target: JSON

    var body: some View {
        if let c = target["category"].string {
            Label(m.categoryName(c), systemImage: "square.grid.2x2")
        } else if let a = target["app"].string {
            AppLabel(id: a)
        } else if let d = target["domain"].string {
            Label(d, systemImage: "globe")
        } else {
            Text("?")
        }
    }
}

struct AppLabel: View {
    let id: String
    var body: some View {
        HStack(spacing: 6) {
            if let icon = AppCatalog.shared.icon(id) {
                Image(nsImage: icon).resizable().frame(width: 18, height: 18)
            } else {
                Image(systemName: "app").frame(width: 18, height: 18)
            }
            Text(AppCatalog.shared.name(id))
        }
        .help(id)
    }
}

/// A list of `{category}`, `{app}` or `{domain}` targets with add buttons.
struct TargetsEditor: View {
    @EnvironmentObject var m: ControlCenter
    let title: String
    var footer: String?
    @Binding var targets: JSON
    @State private var pickingApp = false
    @State private var addingSite = false
    @State private var offer: TemplateOffer?

    var body: some View {
        Section {
            if targets.array.isEmpty {
                Text("Nothing yet: add a category, an app or a website.")
                    .foregroundStyle(.secondary)
            }
            ForEach(Array(targets.array.enumerated()), id: \.offset) { i, t in
                HStack {
                    TargetView(target: t)
                    Spacer()
                    Button {
                        var list = targets.array
                        list.remove(at: i)
                        targets = .array(list)
                    } label: {
                        Image(systemName: "minus.circle.fill").foregroundStyle(.secondary)
                    }
                    .buttonStyle(.borderless)
                    .help("Remove")
                }
            }
            HStack(spacing: 14) {
                Menu {
                    ForEach(m.categoryIds, id: \.self) { id in
                        Button(m.categoryName(id)) { add(["category": .string(id)]) }
                    }
                    if m.categoryIds.isEmpty { Text("No categories yet") }
                } label: {
                    Label("Category", systemImage: "plus")
                }
                .fixedSize()
                Button { pickingApp = true } label: { Label("App…", systemImage: "plus") }
                    .popover(isPresented: $pickingApp) {
                        AppPicker(
                            taken: Set(targets.array.compactMap { $0["app"].string }),
                            note: { id in
                                let names = m.categoriesListing(app: id)
                                return names.isEmpty ? nil : "In " + names.joined(separator: ", ")
                            },
                            pickTemplate: { t in
                                pickingApp = false
                                use(t)
                            }
                        ) { ids in
                            pickingApp = false
                            addSuggesting(ids.map { ["app": .string($0)] })
                        }
                    }
                Button { addingSite = true } label: { Label("Website…", systemImage: "plus") }
                    .popover(isPresented: $addingSite) {
                        WebsiteField { host in
                            addingSite = false
                            addSuggesting([["domain": .string(host)]])
                        }
                    }
            }
            .buttonStyle(.borderless)
        } header: {
            Text(title)
        } footer: {
            if let f = footer { Text(f).foregroundStyle(.secondary) }
        }
        .confirmationDialog(
            offer.map { "\($0.templates[0]["name"].string ?? "It") is a premade category" } ?? "",
            isPresented: Binding(get: { offer != nil }, set: { if !$0 { offer = nil } }),
            titleVisibility: .visible, presenting: offer
        ) { o in
            ForEach(o.templates.prefix(3), id: \.self) { t in
                let existing = m.category(fromTemplate: t["preset"].string ?? "")
                Button(existing != nil ? "Use your “\(m.categoryName(existing!))” category"
                                       : "Use “\(t["name"].string ?? "?")”") { use(t, with: o.targets) }
            }
            Button(o.targets.count == 1 ? "Just \(m.targetLabel(o.targets[0]))" : "Just these \(o.targets.count) apps",
                   role: .cancel) { o.targets.forEach(add) }
        } message: { o in
            let t = o.templates[0]
            Text("\(t["name"].string ?? "It") also covers \(m.templateSummary(t, except: o.targets.map(matcher))). One category covers the app and the site everywhere.")
        }
    }

    private func add(_ t: JSON) {
        if !targets.array.contains(t) { targets = .array(targets.array + [t]) }
    }

    /// Adds apps or a site, unless a premade category contains one: then
    /// asks whether to use that category instead.
    private func addSuggesting(_ ts: [JSON]) {
        guard !ts.isEmpty else { return }
        m.suggest(ts) { list in
            // Not when its category is already a target here.
            let named = Set(targets.array.compactMap { $0["category"].string })
            let fresh = list.filter { tpl in
                m.category(fromTemplate: tpl["preset"].string ?? "").map { !named.contains($0) } ?? true
            }
            if fresh.isEmpty { ts.forEach(add) } else { offer = TemplateOffer(targets: ts, templates: fresh) }
        }
    }

    /// The template's category (copied now if needed), plus the picked
    /// targets it does not cover.
    private func use(_ t: JSON, with picked: [JSON] = []) {
        let pid = t["preset"].string ?? ""
        let cid = m.category(fromTemplate: pid)
            ?? m.addCategory(name: t["name"].string ?? "", template: pid, open: false)
        add(["category": .string(cid)])
        let apps = Set(t["matchers"].array.filter { $0["kind"].string == "app_id" }
            .compactMap { $0["pattern"].string?.lowercased() })
        for p in picked where p["domain"].isNull && !apps.contains(p["app"].string?.lowercased() ?? "") {
            add(p)
        }
    }

    private func matcher(_ t: JSON) -> JSON {
        if let a = t["app"].string { return ["kind": "app_id", "pattern": .string(a)] }
        return ["kind": "domain", "pattern": t["domain"]]
    }
}

/// Apps or a site being added to a rule are part of premade categories.
struct TemplateOffer: Identifiable {
    let id = UUID()
    let targets: [JSON]
    let templates: [JSON]
}

/// Picks one or more apps. Shows where each already is (`note`), keeps
/// apps that are already here (`taken`) from being picked twice, and, with
/// `pickTemplate`, offers premade categories that match the search.
struct AppPicker: View {
    @EnvironmentObject var m: ControlCenter
    var taken: Set<String> = []
    var note: (String) -> String? = { _ in nil }
    var pickTemplate: ((JSON) -> Void)?
    let pick: ([String]) -> Void
    @State private var query = ""
    @State private var selected: [String] = []

    var body: some View {
        let q = query.lowercased().trimmingCharacters(in: .whitespaces)
        let apps = AppCatalog.shared.installed.filter {
            q.isEmpty || $0.name.lowercased().contains(q) || $0.id.lowercased().contains(q)
        }
        let typedId = q.contains(".") && !q.contains(" ") && !apps.contains { $0.id.lowercased() == q }
            ? query.trimmingCharacters(in: .whitespaces) : nil
        // From two letters: one would list most of them.
        let templates = pickTemplate == nil || q.count < 2 ? [] : m.offeredTemplates.filter {
            ($0["name"].string ?? "").lowercased().contains(q) || ($0["group"].string ?? "").lowercased().contains(q)
        }
        VStack(alignment: .leading, spacing: 8) {
            TextField("Search apps or premade categories, or type a bundle id", text: $query)
                .textFieldStyle(.roundedBorder)
                .onSubmit {
                    if !selected.isEmpty { pick(selected) }
                    else if let first = apps.first(where: { !taken.contains($0.id) }) { pick([first.id]) }
                    else if let id = typedId { pick([id]) }
                }
            List {
                if !templates.isEmpty {
                    Section("Premade categories") {
                        ForEach(templates.prefix(4), id: \.self) { t in
                            Button { pickTemplate?(t) } label: {
                                VStack(alignment: .leading, spacing: 2) {
                                    Label(t["name"].string ?? "?", systemImage: "square.stack.3d.up")
                                    if let d = t["description"].string {
                                        Text(d).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                if templates.isEmpty {
                    if let id = typedId { row(id) }
                    ForEach(apps) { app in row(app.id) }
                } else {
                    Section("Apps") {
                        if let id = typedId { row(id) }
                        ForEach(apps) { app in row(app.id) }
                    }
                }
            }
            .frame(height: 320)
            HStack {
                Text(selected.isEmpty ? "Click apps to pick several." : "\(selected.count) picked")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button(selected.count > 1 ? "Add \(selected.count) apps" : "Add") { pick(selected) }
                    .disabled(selected.isEmpty)
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(12)
        .frame(width: 380)
    }

    private func row(_ id: String) -> some View {
        let here = taken.contains(id)
        let on = selected.contains(id)
        return Button {
            if on { selected.removeAll { $0 == id } } else { selected.append(id) }
        } label: {
            HStack {
                Image(systemName: here || on ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(here ? Color.secondary : (on ? Color.accentColor : Color.secondary))
                AppLabel(id: id)
                Spacer()
                if let n = here ? "Already here" : note(id) {
                    Text(n).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(here)
        .opacity(here ? 0.55 : 1)
    }
}

/// "https://www.YouTube.com/Shorts/?x" → "youtube.com/shorts": the host
/// (without www.), and the path when there is one (a part of the site,
/// ADR 0035).
func normalizeSite(_ s: String) -> String {
    var t = s.trimmingCharacters(in: .whitespaces).lowercased()
    if let r = t.range(of: "://") { t = String(t[r.upperBound...]) }
    if let q = t.firstIndex(where: { $0 == "?" || $0 == "#" }) { t = String(t[..<q]) }
    var host = t, path = ""
    if let slash = t.firstIndex(of: "/") { host = String(t[..<slash]); path = String(t[slash...]) }
    if let colon = host.firstIndex(of: ":") { host = String(host[..<colon]) }
    if host.hasPrefix("www.") { host.removeFirst(4) }
    while host.hasSuffix(".") { host.removeLast() }
    while path.hasSuffix("/") { path.removeLast() }
    return host + path
}

struct WebsiteField: View {
    let add: (String) -> Void
    @State private var text = ""

    var body: some View {
        let site = normalizeSite(text)
        let host = site.split(separator: "/", maxSplits: 1).first.map(String.init) ?? ""
        let ok = host.contains(".")
        VStack(alignment: .leading, spacing: 8) {
            TextField("youtube.com or instagram.com/direct", text: $text)
                .textFieldStyle(.roundedBorder)
                .onSubmit { if ok { add(site) } }
            Text(!ok ? "Type a site, like youtube.com, or a part of one, like youtube.com/shorts."
                 : site == host ? "Covers \(host) and its subdomains."
                 : "Covers \(site.dropFirst(host.count)) and below, on \(host) and its subdomains. The browser extension tells parts of sites apart.")
                .font(.caption).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button("Add") { add(site) }.disabled(!ok).keyboardShortcut(.defaultAction)
            }
        }
        .padding(12)
        .frame(width: 320)
    }
}

// MARK: time ranges

/// Weekly time ranges. `required`: schedules and focus need at least one
/// (the core refuses none), so the last one can't be removed; "always" is a
/// range from a time to the same time, every day.
struct TimeRangesEditor: View {
    let title: String
    var emptyMeans = "Always"
    var required = false
    @Binding var ranges: JSON

    var body: some View {
        Section {
            if ranges.array.isEmpty {
                Text(required ? "Add a time range: when this rule applies." : emptyMeans).foregroundStyle(.secondary)
            }
            ForEach(Array(ranges.array.enumerated()), id: \.offset) { i, _ in
                let removable = !required || ranges.array.count > 1
                TimeRangeRow(range: Binding(get: { ranges[i] }, set: { ranges[i] = $0 }), remove: removable ? {
                    var list = ranges.array
                    list.remove(at: i)
                    ranges = list.isEmpty ? .null : .array(list)
                } : nil)
            }
            Button {
                let r: JSON = ["days": ["mon", "tue", "wed", "thu", "fri"], "start": "09:00", "end": "17:00"]
                ranges = .array(ranges.array + [r])
            } label: {
                Label("Add time range", systemImage: "plus")
            }
            .buttonStyle(.borderless)
        } header: {
            Text(title)
        } footer: {
            if required { Text("Same start and end means the whole day.").foregroundStyle(.secondary) }
        }
    }
}

struct TimeRangeRow: View {
    @Binding var range: JSON
    let remove: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 4) {
                ForEach(Array(weekdays.enumerated()), id: \.offset) { i, day in
                    let on = isOn(day)
                    Button(["M", "T", "W", "T", "F", "S", "S"][i]) { toggle(day) }
                        .buttonStyle(.plain)
                        .frame(width: 24, height: 24)
                        .background(Circle().fill(on ? Color.accentColor : Color.secondary.opacity(0.15)))
                        .foregroundStyle(on ? Color.white : Color.primary)
                        .help(day.capitalized)
                }
                Spacer()
                DatePicker("From", selection: $range.time("start", default: "09:00"), displayedComponents: .hourAndMinute)
                    .labelsHidden()
                Text("to")
                DatePicker("To", selection: $range.time("end", default: "17:00"), displayedComponents: .hourAndMinute)
                    .labelsHidden()
                if range["start"].string != range["end"].string {
                    Button("All day") {
                        range["start"] = "00:00"
                        range["end"] = "00:00"
                    }
                    .buttonStyle(.borderless)
                    .help("Make this range cover the whole day")
                }
                if let remove = remove {
                    Button(action: remove) {
                        Image(systemName: "minus.circle.fill").foregroundStyle(.secondary)
                    }
                    .buttonStyle(.borderless)
                    .help("Remove this time range")
                }
            }
            Text(describe()).font(.caption).foregroundStyle(.secondary)
        }
    }

    private var days: [String] { range["days"].array.compactMap { $0.string } }

    private func isOn(_ d: String) -> Bool { days.isEmpty || days.contains(d) }

    private func toggle(_ d: String) {
        var set = Set(days.isEmpty ? weekdays : days)
        if set.contains(d) { set.remove(d) } else { set.insert(d) }
        let ordered = weekdays.filter { set.contains($0) }
        // Every day is written as no list; no day at all is not allowed.
        if ordered.count == 7 { range["days"] = .null }
        else if !ordered.isEmpty { range["days"] = .array(ordered.map { .string($0) }) }
    }

    private func describe() -> String {
        let start = range["start"].string ?? "?", end = range["end"].string ?? "?"
        let when: String
        if days.isEmpty { when = "Every day" }
        else if days == ["mon", "tue", "wed", "thu", "fri"] { when = "Weekdays" }
        else if days == ["sat", "sun"] { when = "Weekends" }
        else { when = days.map { $0.capitalized }.joined(separator: ", ") }
        if start == end { return "\(when), all day" }
        return end < start ? "\(when), \(start) to \(end) the next day" : "\(when), \(start) to \(end)"
    }
}

// MARK: levels

/// Warn / pause / block, as rule specs write them.
struct LevelPicker: View {
    let title: String
    @Binding var level: JSON

    var body: some View {
        Picker(title, selection: Binding<String>(get: {
            if level["friction"] != .null { return "pause" }
            return level.string ?? "block"
        }, set: { v in
            switch v {
            case "pause": if level["friction"].isNull { level = ["friction": aMinute] }
            default: level = .string(v)
            }
        })) {
            Text("Warn me").tag("warn")
            Text("Pause first").tag("pause")
            Text("Block").tag("block")
        }
        if !level["friction"].isNull {
            PausePicker(friction: Binding(get: { level["friction"] }, set: { level = ["friction": $0] }))
        }
    }
}

let aMinute: JSON = ["kind": "delay", "ms": 60000]

/// What a pause asks for (ADR 0048): wait, type a sentence, or scan a code
/// that was chosen on the phone.
struct PausePicker: View {
    @Binding var friction: JSON
    /// The sentence of a rule that names none, as model/src/level.rs has it.
    private static let phrase = "I want to spend my time on this now."

    private var ms: Int { friction["ms"].int ?? 0 }
    private var kind: String {
        switch friction["kind"].string {
        case "delay": return "wait \(ms)"
        case "confirm": return "wait 0"
        default: return friction["kind"].string ?? ""
        }
    }

    var body: some View {
        Picker("To go on", selection: Binding<String>(get: { kind }, set: { v in
            if v == kind || v == "scan" { return }
            if v == "type_phrase" {
                friction = ["kind": "type_phrase"]
            } else {
                let ms = Int(v.dropFirst(5)) ?? 60000
                friction = ms == 0 ? ["kind": "confirm"] : ["kind": "delay", "ms": .number(NSNumber(value: ms))]
            }
        })) {
            ForEach(Set([0, 10_000, 30_000, 60_000, 180_000, 300_000, ms]).sorted(), id: \.self) { ms in
                Text(ms == 0 ? "Only press Continue" : "Wait \(humanDuration(ms / 1000))").tag("wait \(ms)")
            }
            Text("Type a sentence").tag("type_phrase")
            if kind == "scan" { Text("Scan a code: \(friction["label"].string ?? "")").tag("scan") }
        }
        if kind == "type_phrase" {
            TextField("Sentence", text: Binding(get: { friction["text"].string ?? "" }, set: { t in
                let empty = t.trimmingCharacters(in: .whitespaces).isEmpty
                friction = empty ? ["kind": "type_phrase"] : ["kind": "type_phrase", "text": .string(String(t.prefix(300)))]
            }), prompt: Text(Self.phrase))
        }
        Text(kind == "scan"
             ? "On a computer, a wait of three minutes takes its place."
             : "Scanning a QR code or barcode instead can be chosen on the phone.")
            .font(.caption).foregroundStyle(.secondary)
    }
}

/// The pause of a budget that warns, pauses, then blocks: the `default`
/// steps, or the same with another pause. Nil for other steps.
func pauseOf(_ levels: JSON) -> JSON? {
    if levels.isNull || levels.string == "default" { return aMinute }
    let s = levels.array
    guard s.count == 3, !s[1]["level"]["friction"].isNull else { return nil }
    let pause = s[1]["level"]["friction"]
    return levels == stepsWith(pause) ? pause : nil
}

func levelsWith(_ pause: JSON) -> JSON { pause == aMinute ? "default" : stepsWith(pause) }

private func stepsWith(_ pause: JSON) -> JSON {
    [["percent": 80, "level": "warn"],
     ["percent": 100, "level": ["friction": pause]],
     ["percent": 100, "plus": "1m", "level": "block"]]
}

func levelText(_ l: JSON) -> String {
    if l["friction"] != .null {
        switch l["friction"]["kind"].string {
        case "type_phrase": return "pause: a sentence"
        case "scan": return "pause: a code"
        default: break
        }
        let ms = l["friction"]["ms"].int ?? 0
        return ms > 0 ? "pause \(ms / 1000) s" : "pause"
    }
    switch l.string ?? "" {
    case "block": return "blocked"
    case "warn": return "warning"
    default: return "allowed"
    }
}

func levelColor(_ l: JSON) -> Color {
    if l["friction"] != .null { return .orange }
    switch l.string ?? "" {
    case "block": return .red
    case "warn": return .yellow
    default: return .green
    }
}

/// Horizontal bar for lists (time relative to the largest).
struct ShareBar: View {
    let fraction: Double
    var color: Color = .accentColor

    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Capsule().fill(Color.secondary.opacity(0.12))
                Capsule().fill(color).frame(width: max(3, g.size.width * min(1, fraction)))
            }
        }
        .frame(height: 6)
    }
}
