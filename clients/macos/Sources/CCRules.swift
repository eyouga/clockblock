// Control center: rules list and editors.

import SwiftUI

let ruleTypes: [(type: String, title: String, icon: String, help: String)] = [
    ("budget", "Budget", "hourglass", "Time allowed per day or week"),
    ("schedule", "Schedule", "calendar", "Limit at set times"),
    ("focus", "Focus", "scope", "Only what you allow, at set times"),
    ("exception", "Exception", "checkmark.shield", "Lift other rules for some things"),
    ("earning", "Earned time", "leaf", "Useful time gives time on a budget"),
]

func ruleTitle(_ type: String) -> String {
    ruleTypes.first { $0.type == type }?.title ?? type.capitalized
}

func ruleIcon(_ type: String) -> String {
    ruleTypes.first { $0.type == type }?.icon ?? "questionmark"
}

struct RulesView: View {
    @EnvironmentObject var m: ControlCenter

    var body: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                List(selection: $m.selectedRule) {
                    ForEach(m.ruleIds, id: \.self) { id in
                        RuleRow(id: id).tag(id)
                    }
                    .onMove { m.moveRules(from: $0, to: $1) }
                }
                Divider()
                HStack {
                    Menu {
                        ForEach(ruleTypes, id: \.type) { t in
                            Button { m.addRule(t.type) } label: { Label("\(t.title) — \(t.help)", systemImage: t.icon) }
                        }
                    } label: {
                        Label("New rule", systemImage: "plus")
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                    Spacer()
                }
                .padding(8)
            }
            .frame(width: 300)
            Divider()
            if let id = m.selectedRule, m.ruleIds.contains(id) {
                RuleEditor(id: id, rule: m.ruleBinding(id)).id(id)
            } else {
                VStack(spacing: 8) {
                    Image(systemName: "list.bullet.rectangle").font(.system(size: 40)).foregroundStyle(.secondary)
                    Text("Pick a rule to edit it, or add one.").foregroundStyle(.secondary)
                    Text("When rules disagree, the strictest wins; exceptions lift the rules they name.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }
}

struct RuleRow: View {
    @EnvironmentObject var m: ControlCenter
    let id: String

    var body: some View {
        let r = m.rule(id)
        let spec = r["spec"]
        let enabled = r["enabled"].bool ?? true
        HStack(spacing: 10) {
            Image(systemName: ruleIcon(r["type"].string ?? ""))
                .frame(width: 20)
                .foregroundStyle(enabled ? Color.accentColor : .secondary)
            VStack(alignment: .leading, spacing: 2) {
                Text(m.ruleName(id)).lineLimit(1)
                Text(summary(r)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                if let b = m.budget(id) {
                    ShareBar(fraction: Double(b["used_secs"].int ?? 0) / Double(max(1, b["limit_secs"].int ?? 1)))
                        .frame(width: 120)
                }
            }
            Spacer()
            if (spec["targets"].array + spec["allow_only"].array).isEmpty && r["type"].string != "focus" && spec["results"].isNull {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange).help("No target yet")
            }
            if m.pending(kind: "rule", id: id) != nil {
                Image(systemName: "hourglass").foregroundStyle(.orange).help("A change is waiting")
            }
            Toggle("", isOn: m.ruleBinding(id).flag("enabled", default: true))
                .toggleStyle(.switch).controlSize(.mini).labelsHidden()
        }
        .opacity(enabled ? 1 : 0.6)
        .padding(.vertical, 2)
    }

    private func summary(_ r: JSON) -> String {
        let spec = r["spec"]
        let targets = (spec["targets"].array + spec["allow_only"].array).map(m.targetLabel)
        let what = targets.isEmpty ? "nothing yet" : targets.joined(separator: ", ")
        switch r["type"].string ?? "" {
        case "budget":
            let limit = parseDuration(spec["limit"].string ?? "") ?? 0
            return "\(humanDuration(limit)) a \(spec["window"].string == "week" ? "week" : "day") · \(what)"
        case "schedule": return "\(levelText(spec["level"].isNull ? "block" : spec["level"])) at set times · \(what)"
        case "focus": return "only \(what)"
        case "exception": return "lifts rules for \(what)"
        case "earning":
            let d = { (k: String) in humanDuration(parseDuration(spec[k].string ?? "") ?? 0) }
            let gives = "give \(d("gives")) on \(m.budgetName(spec["budget"].string))"
            if let source = spec["results"]["source"].string {
                return "\(spec["every"].int ?? 0) \(spec["results"]["unit"].string ?? "results") \(gives) · \(m.progressName(source))"
            }
            return "\(d("every")) \(gives) · \(what)"
        default: return what
        }
    }
}

struct RuleEditor: View {
    @EnvironmentObject var m: ControlCenter
    let id: String
    @Binding var rule: JSON
    @State private var confirmDelete = false

    var body: some View {
        let type = rule["type"].string ?? ""
        Form {
            if let p = m.pending(kind: "rule", id: id) {
                Section {
                    HStack {
                        Image(systemName: "hourglass").foregroundStyle(.orange)
                        VStack(alignment: .leading) {
                            Text("Waiting: \(m.describeChange(p))")
                            Text("Applies \(dateText(ms: p["effective_ms"].int ?? 0)). Until then the previous version is enforced.")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        PendingButtons(id: p["id"].int ?? 0)
                    }
                }
            }
            Section {
                TextField("Name", text: $rule.text("name"))
                Toggle("Enabled", isOn: $rule.flag("enabled", default: true))
                LabeledContent("Kind") {
                    Label(ruleTitle(type), systemImage: ruleIcon(type))
                }
                LabeledContent("Id") { Text(id).foregroundStyle(.secondary).textSelection(.enabled) }
            }
            switch type {
            case "budget": BudgetFields(id: id, spec: $rule.field("spec"))
            case "schedule": ScheduleFields(spec: $rule.field("spec"))
            case "focus": FocusFields(spec: $rule.field("spec"))
            case "exception": ExceptionFields(id: id, spec: $rule.field("spec"))
            case "earning": EarningFields(id: id, spec: $rule.field("spec"))
            default: Section { Text("This kind of rule can only be edited in the rules file.") }
            }
            Section {
                Button("Delete rule…", role: .destructive) { confirmDelete = true }
                    .confirmationDialog("Delete “\(m.ruleName(id))”?", isPresented: $confirmDelete) {
                        Button("Delete", role: .destructive) { m.deleteRule(id) }
                    } message: {
                        Text(["exception", "earning"].contains(type)
                             ? "Allowing less is a stricter change: it applies at once, unless you made those wait too."
                             : "Removing a limit is a looser change: it waits before applying.")
                    }
            }
        }
        .formStyle(.grouped)
        // A new rule is named after its first target while it still has its
        // placeholder name ("New schedule" → "Schedule: Chrome").
        .onChange(of: (rule["spec"]["targets"].array + rule["spec"]["allow_only"].array).first) { old, new in
            if old == nil, let t = new, ruleTypes.contains(where: { "New \($0.type)" == rule["name"].string }) {
                rule["name"] = .string("\(ruleTitle(type)): \(m.targetLabel(t))")
            }
        }
    }
}

struct BudgetFields: View {
    @EnvironmentObject var m: ControlCenter
    let id: String
    @Binding var spec: JSON

    var body: some View {
        TargetsEditor(title: "Counts time on", footer: "Time on any of these, on any device, adds up.",
                      targets: $spec.field("targets"))
        Section("Limit") {
            DurationStepper(title: "Allowed", seconds: $spec.seconds("limit", default: 3600))
            Picker("Per", selection: $spec.text("window", default: "day")) {
                Text("Day").tag("day")
                Text("Week").tag("week")
            }
            .pickerStyle(.segmented)
            levels
            if let b = m.budget(id) {
                LabeledContent("Used now") {
                    Text("\(humanDuration(b["used_secs"].int ?? 0)) of \(humanDuration(b["limit_secs"].int ?? 0))")
                }
                if let elsewhere = usedElsewhere(b) {
                    LabeledContent("On other devices") { Text(elsewhere) }
                }
                ForEach(b["earning"].array, id: \.self) { e in
                    LabeledContent(e["name"].string ?? "") { Text(earningText(e)) }
                }
            }
        }
    }

    @ViewBuilder private var levels: some View {
        if spec["levels"].string != nil || spec["levels"].isNull {
            Picker("When time runs out", selection: $spec.text("levels", default: "default")) {
                Text("Gentle: warnings only").tag("gentle")
                Text("Default: warn, pause, then block").tag("default")
                Text("Strict: block at the limit").tag("strict")
            }
            Text(levelHelp(spec["levels"].string ?? "default")).font(.caption).foregroundStyle(.secondary)
        } else {
            LabeledContent("When time runs out") { Text("Custom steps (edit in the rules file)") }
        }
    }

    private func levelHelp(_ p: String) -> String {
        switch p {
        case "gentle": return "A warning at 80 % and at 100 %, nothing is blocked."
        case "strict": return "A warning at 80 %, blocked at 100 %."
        default: return "A warning at 80 %, a one-minute pause at 100 %, blocked one minute after the limit."
        }
    }
}

struct DurationStepper: View {
    let title: String
    @Binding var seconds: Int
    @State private var text = ""

    var body: some View {
        LabeledContent(title) {
            HStack {
                TextField("Duration", text: $text, prompt: Text("1h30m"))
                    .labelsHidden()
                    .frame(width: 80)
                    .multilineTextAlignment(.trailing)
                    .onSubmit { commit() }
                    .onAppear { text = durationText(seconds) }
                    .onChange(of: seconds) { _, v in text = durationText(v) }
                Stepper("", value: Binding(get: { seconds }, set: { seconds = max(0, $0) }), step: 300)
                    .labelsHidden()
                Text(humanDuration(seconds)).foregroundStyle(.secondary).frame(width: 90, alignment: .leading)
            }
        }
        .onDisappear { commit() }
    }

    private func commit() {
        if let s = parseDuration(text) { seconds = s } else { text = durationText(seconds) }
    }
}

struct ScheduleFields: View {
    @Binding var spec: JSON

    var body: some View {
        TargetsEditor(title: "Applies to", targets: $spec.field("targets"))
        TimeRangesEditor(title: "When", required: true, ranges: $spec.field("when"))
        Section {
            LevelPicker(title: "During these times", level: $spec.field("level"))
        }
    }
}

struct FocusFields: View {
    @Binding var spec: JSON

    var body: some View {
        TargetsEditor(title: "Allowed during focus",
                      footer: "Everything else gets the level below. Your browser stays open when the clockblock extension is connected; only the allowed sites work in it.",
                      targets: $spec.field("allow_only"))
        TimeRangesEditor(title: "When", required: true, ranges: $spec.field("when"))
        Section {
            LevelPicker(title: "Everything else", level: $spec.field("level"))
        }
    }
}

/// "20 cards": typed, or in steps of 5.
struct CountStepper: View {
    let title: String
    let unit: String
    @Binding var count: Int
    @State private var text = ""

    var body: some View {
        LabeledContent(title) {
            HStack {
                TextField("Number", text: $text)
                    .labelsHidden()
                    .frame(width: 80)
                    .multilineTextAlignment(.trailing)
                    .onSubmit { commit() }
                    .onAppear { text = String(count) }
                    .onChange(of: count) { _, v in text = String(v) }
                Stepper("", onIncrement: { count = (count / 5 + 1) * 5 }, onDecrement: { count = max(1, (count - 1) / 5 * 5) })
                    .labelsHidden()
                Text(unit).foregroundStyle(.secondary).frame(width: 90, alignment: .leading)
            }
        }
        .onDisappear { commit() }
    }

    private func commit() {
        if let n = Int(text), n > 0 { count = n } else { text = String(count) }
    }
}

/// Something useful that gives time on a budget (ADR 0046).
struct EarningFields: View {
    @EnvironmentObject var m: ControlCenter
    let id: String
    @Binding var spec: JSON

    var body: some View {
        if spec["results"].isNull {
            TargetsEditor(title: "Time spent on", footer: "Time on any of these, on any device, adds up.",
                          targets: $spec.field("targets"))
        }
        Section("Gives time") {
            if choices.count > 1 {
                Picker("Earned with", selection: Binding<JSON>(get: { spec["results"] }, set: { setResults($0) })) {
                    ForEach(choices, id: \.self) { Text(title($0)).tag($0) }
                }
            }
            if m.budgetIds.isEmpty {
                Text("Add a budget first: earned time raises its limit.").foregroundStyle(.secondary)
            } else {
                Picker("On the budget", selection: $spec.text("budget")) {
                    if !m.budgetIds.contains(spec["budget"].string ?? "") {
                        Text("Choose one").tag(spec["budget"].string ?? "")
                    }
                    ForEach(m.budgetIds, id: \.self) { Text(m.ruleName($0)).tag($0) }
                }
            }
            if let unit = spec["results"]["unit"].string {
                CountStepper(title: "Every", unit: unit, count: Binding(
                    get: { spec["every"].int ?? 20 },
                    set: { if !spec["results"].isNull { spec["every"] = .int($0) } }))
            } else {
                // Both write once more when they disappear: not over the other's.
                DurationStepper(title: "Every", seconds: Binding(
                    get: { $spec.seconds("every", default: 600).wrappedValue },
                    set: { if spec["results"].isNull { spec["every"] = .string(durationText($0)) } }))
            }
            DurationStepper(title: "Gives", seconds: $spec.seconds("gives", default: 300))
            DurationStepper(title: "At most", seconds: $spec.seconds("at_most", default: 1800))
            Text("It lasts as long as the budget's day or week, and only raises that budget: schedules, focus and other budgets still hold.")
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    /// Time (null), the approved apps, and what the rule has now: its app may
    /// be connected to another device only.
    private var choices: [JSON] {
        var c: [JSON] = [.null]
        for a in m.progressApps where a["approved"].bool == true { c.append(["source": a["source"], "unit": a["unit"]]) }
        if !c.contains(spec["results"]) { c.append(spec["results"]) }
        return c
    }

    private func title(_ r: JSON) -> String {
        guard let source = r["source"].string else { return "Time in apps and on websites" }
        return "\(m.progressName(source)): \(r["unit"].string ?? "results")"
    }

    private func setResults(_ r: JSON) {
        guard r != spec["results"] else { return }
        if r.isNull {
            spec["every"] = "10m"
        } else if spec["results"].isNull {
            spec["targets"] = []
            spec["every"] = 20
        }
        spec["results"] = r
    }
}

struct ExceptionFields: View {
    @EnvironmentObject var m: ControlCenter
    let id: String
    @Binding var spec: JSON

    var body: some View {
        TargetsEditor(title: "Lifts limits on", targets: $spec.field("targets"))
        TimeRangesEditor(title: "When", emptyMeans: "Always", ranges: $spec.field("when"))
        Section("Which rules") {
            Picker("Lifts", selection: Binding<String>(get: { mode }, set: { setMode($0) })) {
                Text("Every rule").tag("all")
                Text("Budgets").tag("budget")
                Text("Schedules").tag("schedule")
                Text("Focus").tag("focus")
                Text("Chosen rules").tag("rules")
            }
            if mode == "rules" {
                ForEach(m.ruleIds.filter { $0 != id }, id: \.self) { rid in
                    Toggle(m.ruleName(rid), isOn: Binding(get: { chosen.contains(rid) }, set: { on in
                        var c = chosen
                        if on { c.append(rid) } else { c.removeAll { $0 == rid } }
                        guard !c.isEmpty else { return } // none would mean every rule
                        spec["overrides"] = .array(c.map { ["rule": .string($0)] })
                    }))
                }
            }
            Picker("Instead", selection: $spec.text("level", default: "allow")) {
                Text("Allow").tag("allow")
                Text("Only warn").tag("warn")
            }
        }
    }

    private var chosen: [String] { spec["overrides"].array.compactMap { $0["rule"].string } }

    private var mode: String {
        let o = spec["overrides"].array
        if o.isEmpty { return "all" }
        if o.count == 1, let k = o[0].string { return k }
        return "rules"
    }

    private func setMode(_ v: String) {
        switch v {
        case "all": spec["overrides"] = .null
        case "rules":
            if let first = m.ruleIds.first(where: { $0 != id }) { spec["overrides"] = [["rule": .string(first)]] }
        default: spec["overrides"] = [.string(v)]
        }
    }
}
