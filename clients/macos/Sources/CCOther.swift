// Control center: categories, changes (waiting and history), settings.

import AppKit
import SwiftUI
import UniformTypeIdentifiers

// MARK: Categories

struct CategoriesView: View {
    @EnvironmentObject var m: ControlCenter
    @State private var creating = false

    var body: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                List(selection: $m.selectedCategory) {
                    ForEach(m.categoryIds, id: \.self) { id in
                        HStack {
                            Image(systemName: "square.grid.2x2").foregroundStyle(Color.accentColor)
                            VStack(alignment: .leading) {
                                Text(m.categoryName(id))
                                let c = m.category(id)
                                let n = m.presetMatchers(c["preset"].string).count + c["matchers"].array.count
                                Text("\(n) app\(n == 1 ? "" : "s") and sites").font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            if m.pending(kind: "category", id: id) != nil {
                                Image(systemName: "hourglass").foregroundStyle(.orange)
                            }
                        }
                        .tag(id)
                    }
                }
                Divider()
                HStack {
                    Button { creating = true } label: { Label("New category", systemImage: "plus") }
                        .buttonStyle(.borderless)
                    Spacer()
                }
                .padding(8)
            }
            .frame(width: 280)
            Divider()
            if let id = m.selectedCategory, m.categoryIds.contains(id) {
                CategoryEditor(id: id, category: m.categoryBinding(id)).id(id)
            } else {
                VStack(spacing: 8) {
                    Image(systemName: "square.grid.2x2").font(.system(size: 40)).foregroundStyle(.secondary)
                    Text("Categories group apps and websites, so one rule covers them all.")
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .sheet(isPresented: $creating) { NewCategorySheet() }
    }
}

struct NewCategorySheet: View {
    @EnvironmentObject var m: ControlCenter
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var preset = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("New category").font(.title2.bold())
            Picker("Start from", selection: $preset) {
                Text("Nothing (pick apps and sites yourself)").tag("")
                ForEach(m.presets.compactMap { $0["preset"].string }, id: \.self) { p in
                    Text(m.presets.first { $0["preset"].string == p }?["name"].string ?? p).tag(p)
                }
            }
            .onChange(of: preset) { _, p in
                if name.isEmpty || m.presets.contains(where: { $0["name"].string == name }) {
                    name = m.presets.first { $0["preset"].string == p }?["name"].string ?? ""
                }
            }
            TextField("Name", text: $name)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Create") {
                    m.addCategory(name: name, preset: preset.isEmpty ? nil : preset)
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
                .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(22)
        .frame(width: 420)
    }
}

struct CategoryEditor: View {
    @EnvironmentObject var m: ControlCenter
    let id: String
    @Binding var category: JSON
    @State private var pickingApp = false
    @State private var addingSite = false

    var body: some View {
        let presetMatchers = m.presetMatchers(category["preset"].string)
        let users = m.rulesUsing(category: id)
        Form {
            if let p = m.pending(kind: "category", id: id) {
                Section {
                    HStack {
                        Image(systemName: "hourglass").foregroundStyle(.orange)
                        Text("Waiting: \(m.describeChange(p)), applies \(dateText(ms: p["effective_ms"].int ?? 0)).")
                        Spacer()
                        Button("Withdraw") { m.cancelPending(p["id"].int ?? 0) }
                    }
                }
            }
            Section {
                TextField("Name", text: $category.text("name"), prompt: Text(m.categoryName(id)))
                Picker("Built-in list", selection: Binding<String>(
                    get: { category["preset"].string ?? "" },
                    set: { category["preset"] = $0.isEmpty ? .null : .string($0) })) {
                    Text("None").tag("")
                    ForEach(m.presets.compactMap { $0["preset"].string }, id: \.self) { p in
                        Text(m.presets.first { $0["preset"].string == p }?["name"].string ?? p).tag(p)
                    }
                }
                LabeledContent("Id") { Text(id).foregroundStyle(.secondary).textSelection(.enabled) }
            }
            Section {
                if category["matchers"].array.isEmpty {
                    Text(presetMatchers.isEmpty ? "Empty: add apps and websites." : "Nothing added to the built-in list.")
                        .foregroundStyle(.secondary)
                }
                ForEach(Array(category["matchers"].array.enumerated()), id: \.offset) { i, matcher in
                    HStack {
                        MatcherView(matcher: matcher)
                        Spacer()
                        Button {
                            var list = category["matchers"].array
                            list.remove(at: i)
                            category["matchers"] = .array(list)
                        } label: { Image(systemName: "minus.circle.fill").foregroundStyle(.secondary) }
                        .buttonStyle(.borderless)
                    }
                }
                HStack(spacing: 14) {
                    Button { pickingApp = true } label: { Label("App…", systemImage: "plus") }
                        .popover(isPresented: $pickingApp) {
                            AppPicker { app in
                                add(["kind": "app_id", "pattern": .string(app)])
                                pickingApp = false
                            }
                        }
                    Button { addingSite = true } label: { Label("Website…", systemImage: "plus") }
                        .popover(isPresented: $addingSite) {
                            WebsiteField { host in
                                add(["kind": "domain", "pattern": .string(host)])
                                addingSite = false
                            }
                        }
                }
                .buttonStyle(.borderless)
            } header: {
                Text(presetMatchers.isEmpty ? "Apps and websites" : "Your additions")
            } footer: {
                Text("A website covers its subdomains: youtube.com includes m.youtube.com.")
                    .foregroundStyle(.secondary)
            }
            if !presetMatchers.isEmpty {
                Section("From the built-in list (\(presetMatchers.count))") {
                    ForEach(Array(presetMatchers.enumerated()), id: \.offset) { _, matcher in
                        MatcherView(matcher: matcher).foregroundStyle(.secondary)
                    }
                }
            }
            Section("Used by") {
                if users.isEmpty { Text("No rule uses this category.").foregroundStyle(.secondary) }
                ForEach(users, id: \.self) { rid in
                    Button { m.selectedRule = rid; m.pane = .rules } label: {
                        Label(m.ruleName(rid), systemImage: ruleIcon(m.rule(rid)["type"].string ?? ""))
                    }
                    .buttonStyle(.link)
                }
                Button("Set a budget for this category…") { m.addRule("budget", target: ["category": .string(id)]) }
                    .buttonStyle(.link)
            }
            Section {
                Button("Delete category", role: .destructive) { m.deleteCategory(id) }
                    .disabled(!users.isEmpty)
                if !users.isEmpty {
                    Text("Remove it from the rules above first.").font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        .formStyle(.grouped)
    }

    private func add(_ matcher: JSON) {
        if !category["matchers"].array.contains(matcher) {
            category["matchers"] = .array(category["matchers"].array + [matcher])
        }
    }
}

struct MatcherView: View {
    let matcher: JSON
    var body: some View {
        let p = matcher["pattern"].string ?? ""
        if matcher["kind"].string == "app_id" { AppLabel(id: p) } else { Label(p, systemImage: "globe") }
    }
}

// MARK: Changes

struct ChangesView: View {
    @EnvironmentObject var m: ControlCenter
    @State private var query = ""

    var body: some View {
        List {
            Section {
                if m.pending.isEmpty { Text("No change is waiting.").foregroundStyle(.secondary) }
                ForEach(Array(m.pending.enumerated()), id: \.offset) { _, p in
                    HStack {
                        Image(systemName: "hourglass").foregroundStyle(.orange)
                        VStack(alignment: .leading) {
                            Text(m.describeChange(p))
                            Text("Applies \(dateText(ms: p["effective_ms"].int ?? 0)) (in \(humanDuration(p["effective_in_secs"].int ?? 0)))")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Withdraw") { m.cancelPending(p["id"].int ?? 0) }
                    }
                }
            } header: {
                Text("Waiting")
            } footer: {
                Text("Looser changes wait before they apply. Withdrawing one keeps the rule as it is now.")
                    .foregroundStyle(.secondary)
            }
            Section {
                ForEach(Array(filtered.enumerated()), id: \.offset) { _, h in HistoryRow(entry: h) }
                if filtered.isEmpty { Text("No change yet.").foregroundStyle(.secondary) }
            } header: {
                HStack {
                    Text("History")
                    Spacer()
                    TextField("Filter", text: $query).textFieldStyle(.roundedBorder).frame(width: 200)
                }
            }
        }
    }

    private var filtered: [JSON] {
        let q = query.lowercased()
        if q.isEmpty { return m.history }
        return m.history.filter {
            ($0["summary"].string ?? "").lowercased().contains(q)
                || ($0["item_id"].string ?? "").lowercased().contains(q)
                || ($0["new"]["name"].string ?? $0["old"]["name"].string ?? "").lowercased().contains(q)
        }
    }
}

struct HistoryRow: View {
    let entry: JSON
    @State private var open = false

    var body: some View {
        let dir = entry["direction"].string ?? ""
        DisclosureGroup(isExpanded: $open) {
            let lines = jsonDiff(entry["old"], entry["new"])
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(lines.enumerated()), id: \.offset) { _, l in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(l.path.isEmpty ? "(whole item)" : l.path).font(.caption.monospaced())
                            .foregroundStyle(.secondary).frame(width: 160, alignment: .leading)
                        Text(l.old).font(.caption.monospaced()).strikethrough(l.old != "—")
                            .foregroundStyle(.red.opacity(0.8)).textSelection(.enabled)
                        Image(systemName: "arrow.right").font(.caption2).foregroundStyle(.secondary)
                        Text(l.new).font(.caption.monospaced()).foregroundStyle(.green).textSelection(.enabled)
                    }
                }
            }
            .padding(.vertical, 4)
        } label: {
            HStack {
                Image(systemName: dir == "tighten" ? "lock.fill" : dir == "loosen" ? "lock.open.fill" : "circle.dotted")
                    .foregroundStyle(dir == "tighten" ? Color.blue : dir == "loosen" ? Color.orange : Color.secondary)
                    .frame(width: 18)
                    .help(dir == "tighten" ? "Stricter" : dir == "loosen" ? "Looser" : "No effect on limits")
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                    Text(entry["summary"].string ?? "").font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                if entry["delayed"].bool == true {
                    Text("after waiting").font(.caption).foregroundStyle(.orange)
                }
                Text(dateText(ms: entry["at_ms"].int ?? 0)).font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private var title: String {
        let kind = entry["kind"].string ?? ""
        let name = entry["new"]["name"].string ?? entry["old"]["name"].string
        let id = entry["item_id"].string ?? ""
        switch kind {
        case "settings": return "Settings"
        case "category": return "Category “\(name.flatMap { $0.isEmpty ? nil : $0 } ?? id)”"
        default: return "Rule “\(name.flatMap { $0.isEmpty ? nil : $0 } ?? id)”"
        }
    }
}

struct DiffLine {
    let path: String
    let old: String
    let new: String
}

/// Field-by-field differences between two definitions.
func jsonDiff(_ a: JSON, _ b: JSON, path: String = "") -> [DiffLine] {
    if a == b { return [] }
    if case .object(let x) = a, case .object(let y) = b {
        return Set(x.keys).union(y.keys).sorted().flatMap { key in
            jsonDiff(x[key] ?? .null, y[key] ?? .null, path: path.isEmpty ? key : "\(path).\(key)")
        }
    }
    if a.isNull, case .object(let y) = b, path.isEmpty {
        return y.keys.sorted().map { DiffLine(path: $0, old: "—", new: compact(y[$0]!)) }
    }
    if b.isNull, case .object(let x) = a, path.isEmpty {
        return x.keys.sorted().map { DiffLine(path: $0, old: compact(x[$0]!), new: "—") }
    }
    return [DiffLine(path: path, old: compact(a), new: compact(b))]
}

func compact(_ j: JSON) -> String {
    if j.isNull { return "—" }
    if let s = j.string { return s }
    guard let data = try? JSONSerialization.data(withJSONObject: j.any, options: [.sortedKeys, .fragmentsAllowed]),
          let s = String(data: data, encoding: .utf8) else { return "?" }
    return s
}

// MARK: Settings

struct SettingsView: View {
    @EnvironmentObject var m: ControlCenter

    var body: some View {
        let settings = Binding<JSON>(get: { m.draft["settings"] }, set: { m.draft["settings"] = $0 })
        Form {
            if let p = m.pending(kind: "settings", id: "settings") {
                Section {
                    HStack {
                        Image(systemName: "hourglass").foregroundStyle(.orange)
                        Text("Waiting: \(m.describeChange(p)), applies \(dateText(ms: p["effective_ms"].int ?? 0)).")
                        Spacer()
                        Button("Withdraw") { m.cancelPending(p["id"].int ?? 0) }
                    }
                }
            }
            Section {
                DatePicker("A day starts at", selection: settings.time("day_start", default: "04:00"),
                           displayedComponents: .hourAndMinute)
            } footer: {
                Text("Daily budgets reset then, and screen time counts late nights in the day before.")
                    .foregroundStyle(.secondary)
            }
            Section {
                PolicyPicker(title: "Stricter changes", policy: settings.field("policy").field("tighten"))
                PolicyPicker(title: "Looser changes", policy: settings.field("policy").field("loosen"))
            } header: {
                Text("When changes apply")
            } footer: {
                Text("Making looser changes faster is itself a looser change, so it waits too.")
                    .foregroundStyle(.secondary)
            }
            Section("Emergency bypass") {
                Stepper("Reason of at least \(settings.wrappedValue["bypass"]["min_reason_len"].int ?? 10) characters",
                        value: settings.field("bypass").number("min_reason_len", default: 10), in: 0...200, step: 5)
                DurationStepper(title: "Default length", seconds: settings.field("bypass").seconds("default_duration", default: 900))
                DurationStepper(title: "Longest", seconds: settings.field("bypass").seconds("max_duration", default: 3600))
                DurationStepper(title: "Wait before it starts", seconds: settings.field("bypass").seconds("delay", default: 0))
            }
            AppListSection(title: "Focus mode never blocks", apps: settings.field("focus_exempt_apps"),
                           footer: "System apps and clockblock itself are always left alone.")
            AppListSection(title: "Browsers with the clockblock extension", apps: settings.field("browsers"),
                           footer: "While their extension is connected, focus mode judges their tabs instead of the whole browser.")
            Section("Rules file") {
                HStack {
                    Button("Export…") { exportFile() }
                    Button("Import…") { importFile() }
                }
                Text("The same rules as a YAML file, for backups or editing by hand. Importing shows what changes before saving.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            Section("About") {
                LabeledContent("Data") {
                    Button("Show in Finder") {
                        NSWorkspace.shared.open(FileManager.default.homeDirectoryForCurrentUser
                            .appendingPathComponent("Library/Application Support/clockblock"))
                    }
                }
            }
        }
        .formStyle(.grouped)
    }

    private func exportFile() {
        m.export { text in
            guard let text = text else { return }
            let panel = NSSavePanel()
            panel.nameFieldStringValue = "clockblock.yaml"
            if panel.runModal() == .OK, let url = panel.url {
                try? text.write(to: url, atomically: true, encoding: .utf8)
            }
        }
    }

    private func importFile() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [UTType(filenameExtension: "yaml"), UTType(filenameExtension: "yml"), .json]
            .compactMap { $0 }
        if panel.runModal() == .OK, let url = panel.url, let text = try? String(contentsOf: url, encoding: .utf8) {
            m.importFile(text)
        }
    }
}

struct PolicyPicker: View {
    let title: String
    @Binding var policy: JSON

    var body: some View {
        let delay = policy["delayed"].string.flatMap(parseDuration)
        Picker(title, selection: Binding<Bool>(
            get: { delay != nil },
            set: { policy = $0 ? ["delayed": "24h"] : "immediate" })) {
            Text("Right away").tag(false)
            Text("After a delay").tag(true)
        }
        if let d = delay {
            Stepper(value: Binding(get: { max(1, d / 3600) },
                                   set: { policy = ["delayed": .string("\(max(1, min(168, $0)))h")] }),
                    in: 1...168) {
                LabeledContent("Wait", value: humanDuration(d))
            }
        }
    }
}

struct AppListSection: View {
    let title: String
    @Binding var apps: JSON
    var footer: String
    @State private var picking = false

    var body: some View {
        Section {
            ForEach(Array(apps.array.enumerated()), id: \.offset) { i, a in
                HStack {
                    AppLabel(id: a.string ?? "")
                    Spacer()
                    Button {
                        var list = apps.array
                        list.remove(at: i)
                        apps = .array(list)
                    } label: { Image(systemName: "minus.circle.fill").foregroundStyle(.secondary) }
                    .buttonStyle(.borderless)
                }
            }
            Button { picking = true } label: { Label("App…", systemImage: "plus") }
                .buttonStyle(.borderless)
                .popover(isPresented: $picking) {
                    AppPicker { id in
                        if !apps.array.contains(.string(id)) { apps = .array(apps.array + [.string(id)]) }
                        picking = false
                    }
                }
        } header: {
            Text(title)
        } footer: {
            Text(footer).foregroundStyle(.secondary)
        }
    }
}
