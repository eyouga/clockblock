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
                                Text(categoryCaption(m, id)).font(.caption).foregroundStyle(.secondary)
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

/// "3 apps and sites, includes Instagram".
func categoryCaption(_ m: ControlCenter, _ id: String) -> String {
    let c = m.category(id)
    let n = c["matchers"].array.count
    var parts = ["\(n) app\(n == 1 ? "" : "s") and sites"]
    let inc = c["includes"].array.compactMap { $0.string }.map { m.categoryName($0) }
    if !inc.isEmpty { parts.append("includes \(inc.formatted(.list(type: .and)))") }
    return parts.joined(separator: ", ")
}

/// A menu of templates grouped by topic and service.
struct TemplateMenuItems: View {
    @EnvironmentObject var m: ControlCenter
    let pick: (JSON) -> Void

    var body: some View {
        let groups = m.templateGroups
        Section("Topics") {
            ForEach(groups.first { $0.name == "Topics" }?.templates ?? [], id: \.self) { t in
                Button(t["name"].string ?? "?") { pick(t) }
            }
        }
        Section("Apps and sites") {
            ForEach(groups.filter { $0.name != "Topics" }, id: \.name) { group in
                if group.templates.count == 1, let t = group.templates.first {
                    Button(t["name"].string ?? "?") { pick(t) }
                } else {
                    Menu(group.name) {
                        ForEach(group.templates, id: \.self) { t in
                            Button(t["name"].string ?? "?") { pick(t) }
                        }
                    }
                }
            }
        }
    }
}

struct NewCategorySheet: View {
    @EnvironmentObject var m: ControlCenter
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var template: JSON?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("New category").font(.title2.bold())
            LabeledContent("Start from") {
                Menu(template?["name"].string ?? "Nothing (pick apps and sites yourself)") {
                    Button("Nothing (pick apps and sites yourself)") { choose(nil) }
                    Divider()
                    TemplateMenuItems { choose($0) }
                }
                .fixedSize()
            }
            if let t = template {
                VStack(alignment: .leading, spacing: 4) {
                    if let d = t["description"].string { Text(d) }
                    Text("Copies \(m.templateSummary(t)). You can change anything afterwards.")
                        .foregroundStyle(.secondary)
                }
                .font(.callout)
            }
            TextField("Name", text: $name)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Create") {
                    m.addCategory(name: name.trimmingCharacters(in: .whitespaces),
                                  template: template?["preset"].string)
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
                .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(22)
        .frame(width: 460)
    }

    private func choose(_ t: JSON?) {
        if name.isEmpty || m.presets.contains(where: { $0["name"].string == name }) {
            name = t?["name"].string ?? ""
        }
        template = t
    }
}

/// An app or site was added to a category that a service template also
/// covers: offer the rest of it.
struct MergeOffer: Identifiable {
    let id = UUID()
    let template: JSON
}

struct CategoryEditor: View {
    @EnvironmentObject var m: ControlCenter
    let id: String
    @Binding var category: JSON
    @State private var picking: String?
    @State private var offer: MergeOffer?

    var body: some View {
        let users = m.rulesUsing(category: id)
        Form {
            if let p = m.pending(kind: "category", id: id) {
                Section {
                    HStack {
                        Image(systemName: "hourglass").foregroundStyle(.orange)
                        Text("Waiting: \(m.describeChange(p)), applies \(dateText(ms: p["effective_ms"].int ?? 0)).")
                        Spacer()
                        PendingButtons(id: p["id"].int ?? 0)
                    }
                }
            }
            Section {
                TextField("Name", text: $category.text("name"), prompt: Text(m.categoryName(id)))
                LabeledContent("Id") { Text(id).foregroundStyle(.secondary).textSelection(.enabled) }
                if let t = m.template(category["template"].string) {
                    LabeledContent("Copied from") { Text(t["name"].string ?? "?").foregroundStyle(.secondary) }
                }
            }
            matcherSection("matchers", header: "Apps and websites",
                           empty: "Empty: add apps and websites, or include other categories.",
                           footer: "A website covers its subdomains: youtube.com includes m.youtube.com. With a path, only that part of the site: instagram.com/direct is Instagram's messages.")
            Section {
                let includes = category["includes"].array.compactMap { $0.string }
                if includes.isEmpty { Text("None.").foregroundStyle(.secondary) }
                ForEach(includes, id: \.self) { cid in
                    HStack {
                        Label(m.categoryName(cid), systemImage: "square.grid.2x2")
                        Text(categoryCaption(m, cid)).font(.caption).foregroundStyle(.secondary)
                        Spacer()
                        removeButton {
                            category["includes"] = .array(category["includes"].array.filter { $0.string != cid })
                        }
                    }
                }
                let options = m.includable(by: id)
                Menu {
                    ForEach(options, id: \.self) { cid in
                        Button(m.categoryName(cid)) {
                            category["includes"] = .array(category["includes"].array + [.string(cid)])
                        }
                    }
                    if options.isEmpty { Text("No other category") }
                } label: { Label("Include a category", systemImage: "plus") }
                .fixedSize()
                .buttonStyle(.borderless)
            } header: {
                Text("Includes")
            } footer: {
                Text("Everything in these categories is in this one too.").foregroundStyle(.secondary)
            }
            matcherSection("excludes", header: "Except",
                           empty: "Nothing left out.",
                           footer: "Left out even when an app, a website or an included category covers it. Parts of websites are told apart in the browser; Android apps count as a whole.")
            Section {
                Menu {
                    TemplateMenuItems { t in m.merge(template: t, into: id) }
                } label: { Label("Add apps and sites from a premade category", systemImage: "square.and.arrow.down") }
                .fixedSize()
                .buttonStyle(.borderless)
            } footer: {
                Text("Premade categories are copied: nothing here changes when they do.").foregroundStyle(.secondary)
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
                let includers = m.categoryIds.filter { m.category($0)["includes"].array.contains(.string(id)) }
                Button("Delete category", role: .destructive) { m.deleteCategory(id) }
                    .disabled(!users.isEmpty || !includers.isEmpty)
                if !users.isEmpty {
                    Text("Remove it from the rules above first.").font(.caption).foregroundStyle(.secondary)
                } else if !includers.isEmpty {
                    Text("Included by \(includers.map { m.categoryName($0) }.formatted(.list(type: .and))): remove it there first.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        .formStyle(.grouped)
        .confirmationDialog(
            offer.map { "\($0.template["name"].string ?? "This service") has more" } ?? "",
            isPresented: Binding(get: { offer != nil }, set: { if !$0 { offer = nil } }),
            titleVisibility: .visible, presenting: offer
        ) { o in
            Button("Add all of \(o.template["name"].string ?? "it")") { m.merge(template: o.template, into: id) }
            Button("Just this one", role: .cancel) {}
        } message: { o in
            Text("\(o.template["name"].string ?? "It") also uses \(m.templateSummary(o.template, except: m.category(id)["matchers"].array)). Add them too?")
        }
    }

    /// Matchers or excludes, with add buttons.
    @ViewBuilder
    private func matcherSection(_ key: String, header: String, empty: String, footer: String) -> some View {
        Section {
            if category[key].array.isEmpty { Text(empty).foregroundStyle(.secondary) }
            ForEach(Array(category[key].array.enumerated()), id: \.offset) { i, matcher in
                HStack {
                    MatcherView(matcher: matcher)
                    Spacer()
                    removeButton {
                        var list = category[key].array
                        list.remove(at: i)
                        category[key] = .array(list)
                    }
                }
            }
            HStack(spacing: 14) {
                Button { picking = "\(key).app" } label: { Label("App…", systemImage: "plus") }
                    .popover(isPresented: Binding(get: { picking == "\(key).app" }, set: { if !$0 { picking = nil } })) {
                        AppPicker(
                            taken: Set(category[key].array.filter { $0["kind"].string == "app_id" }
                                .compactMap { $0["pattern"].string }),
                            note: { app in
                                let names = m.categoriesListing(app: app).filter { $0 != m.categoryName(id) }
                                return names.isEmpty ? nil : "In " + names.joined(separator: ", ")
                            },
                            pickTemplate: key == "matchers" ? { t in
                                picking = nil
                                m.merge(template: t, into: id)
                            } : nil
                        ) { apps in
                            picking = nil
                            add(apps.map { ["kind": "app_id", "pattern": .string($0)] }, to: key,
                                targets: apps.map { ["app": .string($0)] })
                        }
                    }
                Button { picking = "\(key).site" } label: { Label("Website…", systemImage: "plus") }
                    .popover(isPresented: Binding(get: { picking == "\(key).site" }, set: { if !$0 { picking = nil } })) {
                        WebsiteField { site in
                            picking = nil
                            add([["kind": "domain", "pattern": .string(site)]], to: key, targets: [["domain": .string(site)]])
                        }
                    }
            }
            .buttonStyle(.borderless)
        } header: {
            Text(header)
        } footer: {
            Text(footer).foregroundStyle(.secondary)
        }
    }

    private func removeButton(_ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: "minus.circle.fill").foregroundStyle(.secondary) }
            .buttonStyle(.borderless)
            .help("Remove")
    }

    /// Adds matchers; for added apps or a site (not an exception), offers
    /// the rest of a service that contains it.
    private func add(_ matchers: [JSON], to key: String, targets: [JSON]) {
        let list = category[key].array
        category[key] = .array(list + matchers.filter { !list.contains($0) })
        guard key == "matchers" else { return }
        m.suggest(targets) { list in
            let have = Set(m.category(id)["matchers"].array)
            // The whole service, not a section, and only if it adds something.
            if let t = list.first(where: { $0["excludes"].array.isEmpty }),
               t["matchers"].array.contains(where: { !have.contains($0) }) {
                offer = MergeOffer(template: t)
            }
        }
    }
}

struct MatcherView: View {
    let matcher: JSON
    var body: some View {
        let p = matcher["pattern"].string ?? ""
        if matcher["kind"].string == "app_id" {
            AppLabel(id: p)
        } else {
            Label(p, systemImage: p.contains("/") ? "rectangle.split.3x1" : "globe")
        }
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
                        PendingButtons(id: p["id"].int ?? 0)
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
                        PendingButtons(id: p["id"].int ?? 0)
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
            Section {
                DurationStepper(title: "Ask again after", seconds: Binding(
                    get: { settings.field("pause").seconds("lasts", default: 900).wrappedValue },
                    set: { settings.field("pause").seconds("lasts", default: 900).wrappedValue = min(86_400, max(60, $0)) }))
            } header: {
                Text("Pauses")
            } footer: {
                Text("How long an app or site stays open after its pause.").foregroundStyle(.secondary)
            }
            AppListSection(title: "Focus mode never blocks", apps: settings.field("focus_exempt_apps"),
                           footer: "System apps and clockblock itself are always left alone.")
            AppListSection(title: "Browsers with the clockblock extension", apps: settings.field("browsers"),
                           footer: "While their extension is connected, focus mode judges their tabs instead of the whole browser.")
            ProgressSection()
            TimelineSection()
            SharingSection()
            FullAddressSection()
            Section("Rules file") {
                HStack {
                    Button("Export…") { exportFile() }
                    Button("Import…") { importFile() }
                }
                Text("The same rules as a YAML file, for backups or editing by hand. Importing shows what changes before saving.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if m.devAvailable {
                Section {
                    Toggle("Dev mode", isOn: Binding(get: { m.devOn }, set: { m.setDev($0) }))
                    if m.devOn {
                        HStack {
                            Button("Reset usage") { m.resetUsage() }
                                .help("Every budget back to zero for its current day or week. Screen time is kept.")
                            Button("Test blocking…") { m.showTest = true }
                            Button("Raw state…") { m.showRaw = true }
                        }
                    }
                } header: {
                    Text("Developer")
                } footer: {
                    Text(m.devOn
                         ? "Every change applies at once, waiting changes can be applied now, budgets can be reset, and test blocks may last up to a day. Logged in the history."
                         : "For trying clockblock out while it is in alpha. While on, nothing protects your rules: changes apply at once.")
                        .foregroundStyle(.secondary)
                }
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

/// Apps that report results, such as Anki's cards (ADR 0046).
struct ProgressSection: View {
    @EnvironmentObject var m: ControlCenter

    var body: some View {
        Section {
            if m.progressApps.isEmpty {
                Text("None yet. An app asks here once it is connected, for example Anki with its clockblock add-on.")
                    .foregroundStyle(.secondary)
            }
            ForEach(m.progressApps, id: \.self) { a in
                let source = a["source"].string ?? "", name = a["name"].string ?? source
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("\(name): \(a["unit"].string ?? "")")
                        Text(state(a)).font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if a["approved"].bool != true {
                        Button("Allow") { m.progress("progress.approve", source) }
                    }
                    Button(a["approved"].bool == true ? "Remove" : "Refuse") { m.progress("progress.remove", source) }
                }
            }
        } header: {
            Text("Apps that report results")
        } footer: {
            Text("They send which results are new, nothing else. An “Earned time” rule says what those are worth. Allowing an app is a looser change, so it waits like one.")
                .foregroundStyle(.secondary)
        }
    }

    private func state(_ a: JSON) -> String {
        guard a["approved"].bool == true, let from = a["counts_from_ms"].int else { return "Asks to report them" }
        let date = { (ms: Int) in
            Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .abbreviated, time: .shortened)
        }
        if Double(from) / 1000 > Date().timeIntervalSince1970 { return "Counts from \(date(from))" }
        return a["last_ms"].int.map { "Last reported \(date($0))" } ?? "Allowed, nothing reported yet"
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
                    AppPicker(taken: Set(apps.array.compactMap(\.string))) { ids in
                        apps = .array(apps.array + ids.map { .string($0) }.filter { !apps.array.contains($0) })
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


/// Withdraw a waiting change, or (dev mode) apply it now.
struct PendingButtons: View {
    @EnvironmentObject var m: ControlCenter
    let id: Int

    var body: some View {
        if m.devOn {
            Button("Apply now") { m.applyPending(id) }
        }
        Button("Withdraw") { m.cancelPending(id) }
    }
}

/// Dev mode: what the core decided, as JSON (ADR 0036).
struct RawStateSheet: View {
    @EnvironmentObject var m: ControlCenter
    @State private var text = "Loading…"

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Raw state").font(.title2.bold())
            Text("The desired state enforcers apply, then the status the control center shows.")
                .foregroundStyle(.secondary)
            ScrollView {
                Text(text).font(.system(.caption, design: .monospaced)).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(minHeight: 380)
            .background(RoundedRectangle(cornerRadius: 6).fill(Color(nsColor: .textBackgroundColor)))
            HStack {
                Button("Refresh") { load() }
                Button("Copy") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(text, forType: .string)
                }
                Spacer()
                Button("Done") { m.showRaw = false }.keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 620)
        .onAppear { load() }
    }

    private func load() {
        m.rawState { t in text = t }
    }
}
