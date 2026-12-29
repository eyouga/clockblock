// Control center: window layout, saving, Today and Screen Time.

import AppKit
import Charts
import SwiftUI

struct RootView: View {
    @EnvironmentObject var m: ControlCenter

    var body: some View {
        NavigationSplitView {
            List(Pane.allCases, selection: $m.pane) { p in
                Label(p.title, systemImage: p.icon)
                    .badge(p == .changes ? m.pending.count : 0)
                    .tag(p)
            }
            .navigationSplitViewColumnWidth(min: 170, ideal: 190, max: 240)
        } detail: {
            VStack(spacing: 0) {
                if !m.connected {
                    HStack {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                        Text("clockblockd is not running, so nothing is tracked or enforced. Start it with `clockblockctl install`.")
                        Spacer()
                    }
                    .padding(10)
                    .background(Color.orange.opacity(0.12))
                }
                pane.frame(maxWidth: .infinity, maxHeight: .infinity)
                if m.dirty { SaveBar() }
            }
        }
        .sheet(item: $m.review) { ReviewSheet(report: $0) }
        .sheet(isPresented: $m.showBypass) { BypassSheet() }
        .sheet(isPresented: $m.showTest) { TestSheet() }
        .sheet(isPresented: $m.showRaw) { RawStateSheet() }
        .alert("Not saved", isPresented: Binding(get: { m.errorMessage != nil },
                                                 set: { if !$0 { m.errorMessage = nil } })) {
            Button("OK") {}
        } message: {
            Text(m.errorMessage ?? "")
        }
        .frame(minWidth: 900, minHeight: 580)
    }

    @ViewBuilder private var pane: some View {
        switch m.pane ?? .today {
        case .today: TodayView()
        case .timeline: TimelineView()
        case .screenTime: ScreenTimeView()
        case .rules: RulesView()
        case .categories: CategoriesView()
        case .changes: ChangesView()
        case .settings: SettingsView()
        }
    }
}

struct SaveBar: View {
    @EnvironmentObject var m: ControlCenter

    var body: some View {
        HStack {
            Image(systemName: "pencil.circle.fill").foregroundStyle(Color.accentColor)
            Text("Unsaved changes")
            Spacer()
            Button("Discard") { m.discard() }
            Button("Review and save…") { m.startReview() }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut("s", modifiers: .command)
        }
        .padding(10)
        .background(.bar)
        .overlay(Divider(), alignment: .top)
    }
}

struct ReviewSheet: View {
    @EnvironmentObject var m: ControlCenter
    let report: ReviewReport

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Review changes").font(.title2.bold())
            if report.isEmpty {
                Text("Nothing changes: this is already what you asked for.").foregroundStyle(.secondary)
            }
            if !report.applied.isEmpty {
                group("Applies now", "checkmark.circle.fill", .green, report.applied.map(m.describeChange))
            }
            if !report.waiting.isEmpty {
                group("Waits before applying", "hourglass", .orange, report.waiting.map {
                    "\(m.describeChange($0)) — on \(dateText(ms: $0["effective_ms"].int ?? 0))"
                })
                Text("Looser changes wait, so a weak moment can't undo your rules. You can withdraw them in Changes until then.")
                    .font(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !report.withdrawn.isEmpty {
                group("Withdrawn", "arrow.uturn.backward.circle.fill", .blue, report.withdrawn)
            }
            HStack {
                Spacer()
                Button("Cancel") { m.review = nil }.keyboardShortcut(.cancelAction)
                Button(report.isEmpty ? "Close" : "Save") {
                    if report.isEmpty { m.review = nil } else { m.save(report) }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(m.saving)
            }
        }
        .padding(22)
        .frame(width: 520)
    }

    private func group(_ title: String, _ icon: String, _ color: Color, _ lines: [String]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(title, systemImage: icon).foregroundStyle(color).font(.headline)
            ForEach(lines, id: \.self) { Text("• " + $0).fixedSize(horizontal: false, vertical: true) }
        }
    }
}

// MARK: Today

struct TodayView: View {
    @EnvironmentObject var m: ControlCenter

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                HStack(alignment: .firstTextBaseline) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Today").font(.largeTitle.bold())
                        Text(Date().formatted(date: .complete, time: .omitted)).foregroundStyle(.secondary)
                    }
                    Spacer()
                    VStack(alignment: .trailing, spacing: 2) {
                        Text(humanDuration(m.todayScreen["total_secs"].int ?? 0)).font(.title.bold())
                        let several = m.todayScreen["devices"].array.filter { ($0["secs"].int ?? 0) > 0 }.count > 1
                        Text(several ? "screen time, all devices" : "screen time").foregroundStyle(.secondary)
                    }
                }

                if m.status["default_level"].string != "allow" && !m.status["default_level"].isNull {
                    callout("scope", .purple, "Focus mode is on: only what your focus rule allows works.")
                }
                if m.devOn {
                    callout("hammer", .orange, "Dev mode is on: every change applies at once. Turn it off in Settings → Developer.")
                }
                if m.sharing["asks"].bool == true {
                    callout("rectangle.connected.to.line.below", .blue,
                            "Your devices can show each other's timeline.",
                            action: "Choose…") { m.pane = .timeline }
                }
                bypassCard

                card("Budgets", icon: "hourglass") {
                    let budgets = m.status["budgets"].array
                    if budgets.isEmpty {
                        empty("No budgets yet.", action: "Add a budget") { m.addRule("budget") }
                    }
                    ForEach(Array(budgets.enumerated()), id: \.offset) { _, b in BudgetRow(budget: b) }
                }

                card("In effect now", icon: "bolt.shield") {
                    // `active` is schedules and focus; a budget running out limits too.
                    let active = m.status["budgets"].array.filter { $0["level"].string != "allow" } + m.status["active"].array
                    if active.isEmpty { Text("Nothing is limited right now.").foregroundStyle(.secondary) }
                    ForEach(Array(active.enumerated()), id: \.offset) { _, a in
                        HStack {
                            Circle().fill(levelColor(a["level"])).frame(width: 8, height: 8)
                            Text(a["name"].string ?? "")
                            Spacer()
                            Text(levelText(a["level"])).foregroundStyle(.secondary)
                        }
                    }
                }

                HStack(alignment: .top, spacing: 16) {
                    card("Most used today", icon: "chart.bar") {
                        let items = Array((m.todayScreen["apps"].array + m.todayScreen["domains"].array)
                            .sorted { ($0["secs"].int ?? 0) > ($1["secs"].int ?? 0) }.prefix(6))
                        if items.isEmpty { Text("Nothing recorded yet today.").foregroundStyle(.secondary) }
                        ForEach(Array(items.enumerated()), id: \.offset) { _, t in
                            HStack {
                                TargetView(target: targetRef(t["target"]))
                                Spacer()
                                Text(humanDuration(t["secs"].int ?? 0)).monospacedDigit().foregroundStyle(.secondary)
                            }
                        }
                        Button("Open Screen Time") { m.span = .day; m.endDay = nil; m.pane = .screenTime }
                            .buttonStyle(.link)
                    }
                    card("Devices and browsers", icon: "desktopcomputer") {
                        let sources = m.status["sources"].array
                        if sources.isEmpty { Text("No activity source connected.").foregroundStyle(.secondary) }
                        ForEach(Array(sources.enumerated()), id: \.offset) { _, s in
                            HStack {
                                Circle().fill(s["alive"].bool == true ? Color.green : Color.secondary)
                                    .frame(width: 8, height: 8)
                                Text(sourceName(s))
                                Spacer()
                                Text(s["alive"].bool == true ? (s["state"].string ?? "") : "gone")
                                    .foregroundStyle(.secondary)
                            }
                        }
                        if !sources.contains(where: { $0["kind"].string == "browser" }) {
                            Text("The browser extension is not connected: websites are not tracked or limited.")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }

                if !m.pending.isEmpty {
                    callout("hourglass", .orange,
                            "\(m.pending.count) looser change\(m.pending.count == 1 ? " is" : "s are") waiting.",
                            action: "Show") { m.pane = .changes }
                }
            }
            .padding(24)
        }
    }

    private var bypassCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !m.status["test"].isNull {
                let t = m.status["test"]
                let names = t["targets"].array.map { x in
                    x["host"].string ?? AppCatalog.shared.name(x["platform_id"].string ?? "")
                }
                callout("testtube.2", .blue,
                        "Test: \(levelText(t["level"])) on \(names.joined(separator: ", ")), \(leftText(t["left_secs"].int ?? 0)) left. Open one to see it enforced.",
                        action: "End test") { m.endTest() }
            }
            if !m.status["bypass"].isNull {
                let b = m.status["bypass"]
                callout("exclamationmark.shield.fill", .red,
                        "Emergency bypass: \(leftText(b["left_secs"].int ?? 0)) left. “\(b["reason"].string ?? "")”",
                        action: "End now") { m.endBypass() }
            }
            HStack {
                Spacer()
                if m.status["test"].isNull {
                    Button { m.showTest = true } label: {
                        Label("Test blocking…", systemImage: "testtube.2")
                    }
                }
                if m.status["bypass"].isNull {
                    Button { m.showBypass = true } label: {
                        Label("Emergency bypass…", systemImage: "exclamationmark.shield")
                    }
                }
            }
        }
    }

    private func sourceName(_ s: JSON) -> String {
        let name = s["source"].string ?? "?"
        let pretty = ["macos": "This Mac", "zen": "Zen", "firefox": "Firefox"][name] ?? name.capitalized
        if s["kind"].string == "browser", let t = s["targets"].array.first?["host"].string {
            return "\(pretty) extension — \(t)"
        }
        if let t = s["targets"].array.first?["platform_id"].string {
            return "\(pretty) — \(AppCatalog.shared.name(t))"
        }
        return pretty
    }
}

/// `{kind: app, platform_id}` (core Target) → `{app: id}` (rule target).
func targetRef(_ t: JSON) -> JSON {
    if let id = t["platform_id"].string { return ["app": .string(id)] }
    if let h = t["host"].string { return ["domain": .string(h)] }
    return .null
}

/// The part of a combined budget other devices used, from a minute up.
func usedElsewhere(_ budget: JSON) -> String? {
    if let n = budget["videos"]["elsewhere"].int { return n > 0 ? String(n) : nil }
    guard let secs = budget["elsewhere_secs"].int, secs >= 60 else { return nil }
    return humanDuration(secs)
}

/// What a budget used and allows: seconds, or videos (ADR 0047).
func budgetUse(_ b: JSON) -> (used: Int, limit: Int) {
    let v = b["videos"]
    return v.isNull
        ? (b["used_secs"].int ?? 0, max(1, b["limit_secs"].int ?? 1))
        : (v["used"].int ?? 0, max(1, v["limit"].int ?? 1))
}

func budgetText(_ b: JSON) -> String {
    let (used, limit) = budgetUse(b)
    if b["videos"].isNull { return "\(humanDuration(used)) of \(humanDuration(limit))" }
    return "\(used) of \(limit) video\(limit == 1 ? "" : "s")"
}

/// "+10 min · 12 min from before · 4 min of 10 min toward 5 min more", or "14 of 20 cards toward…",
/// for one of a budget's `earning`.
func earningText(_ e: JSON) -> String {
    let n = { (k: String) in e[k].int ?? 0 }
    let earned = n("earned_secs"), every = max(1, n("every")), done = n("done") % every
    let have = earned > 0 ? "+\(humanDuration(earned))" : nil
    let kept = n("kept_secs") > 0 ? "\(humanDuration(n("kept_secs"))) from before" : nil
    // Said before someone saves up for nothing (ADR 0053).
    let full = e["keep_secs"].int.flatMap { n("later_secs") >= $0 ? "more doesn’t stay: \(humanDuration($0)) is the most" : nil }
    if earned >= n("at_most_secs") { return [have, kept, "all there is to earn"].compactMap { $0 }.joined(separator: " · ") }
    let more = min(n("gives_secs"), n("at_most_secs") - earned)
    let toward = e["unit"].string.map { "\(done) of \(every) \($0)" } ?? "\(humanDuration(done)) of \(humanDuration(every))"
    let next = "\(toward) toward \(humanDuration(more)) more"
    return [have, kept, next, full].compactMap { $0 }.joined(separator: " · ")
}

struct BudgetRow: View {
    @EnvironmentObject var m: ControlCenter
    let budget: JSON

    var body: some View {
        let (used, limit) = budgetUse(budget)
        let level = budget["level"]
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                if budget["counting"].bool == true {
                    Image(systemName: "record.circle").foregroundStyle(.red).help("Counting now")
                }
                Button(budget["name"].string ?? "") {
                    m.selectedRule = budget["rule"].string
                    m.pane = .rules
                }
                .buttonStyle(.plain)
                Spacer()
                Text(budgetText(budget)).monospacedDigit()
                if m.devOn, used > 0 {
                    Button { m.resetUsage(rule: budget["rule"].string) } label: {
                        Image(systemName: "arrow.counterclockwise")
                    }
                    .buttonStyle(.borderless)
                    .help("Dev mode: put this budget back to zero")
                }
                if level.string != "allow" {
                    Text(levelText(level)).font(.caption.bold()).padding(.horizontal, 6).padding(.vertical, 2)
                        .background(Capsule().fill(levelColor(level).opacity(0.2)))
                }
            }
            ShareBar(fraction: Double(used) / Double(limit),
                     color: used >= limit ? .red : (Double(used) >= 0.8 * Double(limit) ? .orange : .accentColor))
            ForEach(budget["earning"].array, id: \.self) { e in
                HStack(spacing: 4) {
                    Image(systemName: ruleIcon("earning"))
                    Text("\(e["name"].string ?? ""): \(earningText(e))")
                }
                .font(.caption).foregroundStyle(e["counting"].bool == true ? Color.accentColor : .secondary)
            }
            HStack {
                Text(budget["window"].string == "visit"
                     ? "Each time you open it"
                     : "Resets in \(humanDuration(budget["resets_in_secs"].int ?? 0))")
                Spacer()
                if let elsewhere = usedElsewhere(budget) { Text("\(elsewhere) on other devices") }
            }
            .font(.caption).foregroundStyle(.secondary)
        }
        .padding(.vertical, 2)
    }
}

func card<Content: View>(_ title: String, icon: String, @ViewBuilder _ content: () -> Content) -> some View {
    VStack(alignment: .leading, spacing: 10) {
        Label(title, systemImage: icon).font(.headline)
        content()
    }
    .padding(14)
    .frame(maxWidth: .infinity, alignment: .leading)
    .background(RoundedRectangle(cornerRadius: 10).fill(Color(nsColor: .controlBackgroundColor)))
    .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.secondary.opacity(0.15)))
}

func callout(_ icon: String, _ color: Color, _ text: String,
             action: String? = nil, _ perform: (() -> Void)? = nil) -> some View {
    HStack {
        Image(systemName: icon).foregroundStyle(color)
        Text(text).fixedSize(horizontal: false, vertical: true)
        Spacer()
        if let a = action, let p = perform { Button(a, action: p) }
    }
    .padding(12)
    .background(RoundedRectangle(cornerRadius: 10).fill(color.opacity(0.1)))
}

func empty(_ text: String, action: String, _ perform: @escaping () -> Void) -> some View {
    HStack {
        Text(text).foregroundStyle(.secondary)
        Button(action, action: perform).buttonStyle(.link)
    }
}

struct BypassSheet: View {
    @EnvironmentObject var m: ControlCenter
    @State private var reason = ""
    @State private var minutes = 15
    @State private var error: String?

    var body: some View {
        let bypass = m.desired["settings"]["bypass"]
        let minLen = bypass["min_reason_len"].int ?? 10
        let maxMin = max(5, (parseDuration(bypass["max_duration"].string ?? "1h") ?? 3600) / 60)
        VStack(alignment: .leading, spacing: 14) {
            Text("Emergency bypass").font(.title2.bold())
            Text("Lifts every block for a while. It is logged with your reason.")
                .foregroundStyle(.secondary)
            TextField("Why do you need it?", text: $reason, axis: .vertical)
                .lineLimit(3...5)
                .textFieldStyle(.roundedBorder)
            if reason.count < minLen {
                Text("At least \(minLen) characters.").font(.caption).foregroundStyle(.secondary)
            }
            Stepper("For \(minutes) min", value: $minutes, in: 5...maxMin, step: 5)
            if let e = error { Text(e).foregroundStyle(.red) }
            HStack {
                Spacer()
                Button("Cancel") { m.showBypass = false }.keyboardShortcut(.cancelAction)
                Button("Start bypass") {
                    m.startBypass(reason: reason, minutes: minutes) { err in
                        if let err = err { error = err } else { m.showBypass = false }
                    }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(reason.count < minLen)
            }
        }
        .padding(22)
        .frame(width: 420)
        .onAppear {
            minutes = max(5, (parseDuration(bypass["default_duration"].string ?? "15m") ?? 900) / 60)
        }
    }
}

/// Test blocking (ADR 0034): limits a few apps or sites for a few minutes
/// without a rule, to see enforcement work.
struct TestSheet: View {
    @EnvironmentObject var m: ControlCenter
    // Harmless defaults: one app and one site test both enforcers at once.
    @State private var targets: [JSON] = [["app": .string("com.apple.calculator")], ["domain": .string("example.com")]]
    @State private var level = "block"
    @State private var minutes = 2
    @State private var error: String?
    @State private var pickingApp = false
    @State private var addingSite = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Test blocking").font(.title2.bold())
            Text("Limits a few apps or sites for a few minutes without writing a rule, so you can see enforcement work. It only adds limits, ends on its own, and the emergency bypass lifts it.")
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 6) {
                if targets.isEmpty { Text("Add an app or a website.").foregroundStyle(.secondary) }
                ForEach(Array(targets.enumerated()), id: \.offset) { i, t in
                    HStack {
                        TargetView(target: t)
                        Spacer()
                        Button { targets.remove(at: i) } label: {
                            Image(systemName: "minus.circle.fill").foregroundStyle(.secondary)
                        }
                        .help("Remove")
                    }
                }
                HStack(spacing: 14) {
                    Button { pickingApp = true } label: { Label("App…", systemImage: "plus") }
                        .popover(isPresented: $pickingApp) {
                            AppPicker(taken: Set(targets.compactMap { $0["app"].string })) { ids in
                                ids.forEach { add(["app": .string($0)]) }
                                pickingApp = false
                            }
                        }
                    Button { addingSite = true } label: { Label("Website…", systemImage: "plus") }
                        .popover(isPresented: $addingSite) {
                            WebsiteField { host in
                                add(["domain": .string(host)])
                                addingSite = false
                            }
                        }
                }
            }
            .buttonStyle(.borderless)
            Picker("Level", selection: $level) {
                Text("Block").tag("block")
                Text("Pause").tag("pause")
                Text("Warn").tag("warn")
            }
            .pickerStyle(.segmented)
            Text(level == "pause" ? "A 10 s pause before the app or site opens."
                 : level == "warn" ? "A notification when it opens."
                 : "The block screen instead of the app or site.")
                .font(.caption).foregroundStyle(.secondary)
            if m.devOn {
                Stepper("For \(humanDuration(minutes * 60))", value: $minutes, in: 1...1440,
                        step: minutes < 10 ? 1 : (minutes < 60 ? 5 : 30))
            } else {
                Stepper("For \(minutes) min", value: $minutes, in: 1...10)
            }
            if let e = error { Text(e).foregroundStyle(.red) }
            HStack {
                Spacer()
                Button("Cancel") { m.showTest = false }.keyboardShortcut(.cancelAction)
                Button("Start test") {
                    m.startTest(targets, level: levelValue, minutes: minutes) { err in
                        if let err = err { error = err } else { m.showTest = false }
                    }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(targets.isEmpty)
            }
        }
        .padding(22)
        .frame(width: 440)
    }

    private var levelValue: Any {
        switch level {
        case "pause": return ["friction": ["kind": "delay", "ms": 10_000]]
        case "warn": return "warn"
        default: return "block"
        }
    }

    private func add(_ t: JSON) {
        if !targets.contains(t) { targets.append(t) }
    }
}

// MARK: Screen Time

struct ScreenTimeView: View {
    @EnvironmentObject var m: ControlCenter
    @State private var sorting = false

    var body: some View {
        let s = m.screen
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                header(s)
                if s["recording"].bool == false {
                    callout("pause.circle", .orange, "The timeline is off, and Screen Time is worked out from it: nothing is recorded.",
                            action: "Settings") { m.pane = .settings }
                }
                chart(s)
                    .frame(height: 200)
                if m.timelineDevice == "all" {
                    PerDevice(devices: s["devices"].array, together: s["total_secs"].int ?? 0)
                }
                categories(s)
                HStack(alignment: .top, spacing: 16) {
                    card("Apps", icon: "app.badge") { targets(s["apps"].array) }
                    card("Websites", icon: "globe") {
                        targets(s["domains"].array)
                        if s["domains"].array.isEmpty {
                            Text("Websites are tracked by the browser extension.").font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
            .padding(24)
        }
        .onAppear { m.openTimeline() }
    }

    private func header(_ s: JSON) -> some View {
        let total = s["total_secs"].int ?? 0
        let days = max(1, s["days"].array.count)
        let atToday = m.endDay == nil || m.endDay == m.today
        return HStack(alignment: .center) {
            VStack(alignment: .leading, spacing: 2) {
                Text(rangeTitle(s)).font(.largeTitle.bold())
                Text(days > 1 ? "\(humanDuration(total)) in all, \(humanDuration(total / days)) a day on average"
                              : "\(humanDuration(total)) of screen time")
                    .foregroundStyle(.secondary)
            }
            Spacer()
            DevicePicker(devices: s["devices"].array)
            Picker("", selection: $m.span) {
                ForEach(Span.allCases) { Text($0.rawValue).tag($0) }
            }
            .pickerStyle(.segmented)
            .frame(width: 220)
            Button { shift(-1) } label: { Image(systemName: "chevron.left") }
                .disabled((s["from_day"].int ?? 0) <= (s["first_day"].int ?? .max))
            Button { shift(1) } label: { Image(systemName: "chevron.right") }.disabled(atToday)
            Button("Today") { m.endDay = nil }.disabled(atToday)
        }
    }

    private func shift(_ dir: Int) {
        guard let today = m.today else { return }
        let end = (m.endDay ?? today) + dir * m.span.days
        m.endDay = end >= today ? nil : end
    }

    private func rangeTitle(_ s: JSON) -> String {
        let days = s["days"].array
        guard let first = days.first?["date"].string, let last = days.last?["date"].string else { return "Screen Time" }
        let f = DateFormatter()
        f.dateFormat = "yyyy-MM-dd"
        let fmt = { (d: String) in f.date(from: d)?.formatted(.dateTime.weekday(.wide).day().month(.wide)) ?? d }
        if days.count == 1 {
            if s["to_day"].int == s["today"].int { return "Today" }
            if let t = s["today"].int, s["to_day"].int == t - 1 { return "Yesterday" }
            return fmt(last)
        }
        let short = { (d: String) in f.date(from: d)?.formatted(.dateTime.day().month(.abbreviated)) ?? d }
        return "\(short(first)) – \(short(last))"
    }

    struct Bar: Identifiable {
        let id: Int
        let label: String
        let minutes: Double
    }

    private func chart(_ s: JSON) -> some View {
        let bars: [Bar]
        if s["days"].array.count <= 1 {
            let hours = s["hours"].array.compactMap { $0.int }
            let start = s["day_start_hour"].int ?? 0
            bars = (0..<24).map { i in
                let h = (start + i) % 24
                return Bar(id: i, label: String(format: "%02d", h),
                           minutes: hours.indices.contains(h) ? Double(hours[h]) / 60 : 0)
            }
        } else {
            let f = DateFormatter()
            f.dateFormat = "yyyy-MM-dd"
            let many = s["days"].array.count > 10
            bars = s["days"].array.enumerated().map { i, d in
                let date = f.date(from: d["date"].string ?? "")
                let label = date.map { many ? $0.formatted(.dateTime.day()) : $0.formatted(.dateTime.weekday(.abbreviated)) } ?? "?"
                return Bar(id: i, label: "\(label)\u{200B}\(i)", minutes: Double(d["secs"].int ?? 0) / 60)
            }
        }
        let hourly = s["days"].array.count <= 1
        return Chart(bars) { b in
            BarMark(x: .value("When", b.label), y: .value(hourly ? "Minutes" : "Hours", hourly ? b.minutes : b.minutes / 60))
                .foregroundStyle(Color.accentColor.gradient)
                .cornerRadius(3)
        }
        .chartXAxis {
            AxisMarks { v in
                AxisValueLabel {
                    if let l = v.as(String.self) { Text(l.components(separatedBy: "\u{200B}").first ?? l) }
                }
            }
        }
        .chartYAxisLabel(hourly ? "min" : "h")
    }

    private func categories(_ s: JSON) -> some View {
        let cats = s["categories"].array
        let unsorted = s["unsorted_secs"].int ?? 0
        return Group {
            if !cats.isEmpty || unsorted > 0 {
                card("Categories", icon: "square.grid.2x2") {
                    let top = max(cats.first?["secs"].int ?? 1, unsorted)
                    ForEach(Array(cats.enumerated()), id: \.offset) { _, c in
                        let id = c["id"].string ?? ""
                        HStack {
                            Text(c["name"].string.flatMap { $0.isEmpty ? nil : $0 } ?? m.categoryName(id))
                                .frame(width: 160, alignment: .leading)
                            ShareBar(fraction: Double(c["secs"].int ?? 0) / Double(max(1, top)))
                            Text(humanDuration(c["secs"].int ?? 0)).monospacedDigit().frame(width: 90, alignment: .trailing)
                        }
                        .contextMenu { limitMenu(["category": .string(id)]) }
                    }
                    if unsorted > 0 {
                        Button { sorting.toggle() } label: {
                            HStack {
                                HStack(spacing: 5) {
                                    Text("No category")
                                    Image(systemName: sorting ? "chevron.down" : "chevron.right").font(.caption)
                                }
                                .foregroundStyle(.secondary)
                                .frame(width: 160, alignment: .leading)
                                ShareBar(fraction: Double(unsorted) / Double(max(1, top)), color: .secondary.opacity(0.6))
                                Text(humanDuration(unsorted)).monospacedDigit().frame(width: 90, alignment: .trailing)
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help("Apps and websites that are in no category")
                        if sorting {
                            Divider()
                            UnsortedList(items: (s["apps"].array + s["domains"].array)
                                .filter { $0["unsorted"].bool == true }
                                .sorted { ($0["secs"].int ?? 0) > ($1["secs"].int ?? 0) })
                        }
                    }
                }
            }
        }
    }

    private func targets(_ items: [JSON]) -> some View {
        let top = items.first?["secs"].int ?? 1
        return ForEach(Array(items.prefix(25).enumerated()), id: \.offset) { _, t in
            let ref = targetRef(t["target"])
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    TargetView(target: ref).lineLimit(1)
                    Spacer()
                    Text(humanDuration(t["secs"].int ?? 0)).monospacedDigit().foregroundStyle(.secondary)
                    Menu {
                        limitMenu(ref)
                    } label: {
                        Image(systemName: "ellipsis.circle")
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                }
                ShareBar(fraction: Double(t["secs"].int ?? 0) / Double(max(1, top)), color: .secondary.opacity(0.6))
                if !t["categories"].array.isEmpty {
                    Text(t["categories"].array.compactMap { $0.string }.map(m.categoryName).joined(separator: ", "))
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            .contextMenu { limitMenu(ref) }
        }
    }

    @ViewBuilder private func limitMenu(_ target: JSON) -> some View {
        Button("Set a daily budget…") { m.addRule("budget", target: target) }
        Button("Block on a schedule…") { m.addRule("schedule", target: target) }
        if target["category"].isNull {
            Menu("Add to category") {
                ForEach(m.categoryIds, id: \.self) { id in
                    Button(m.categoryName(id)) {
                        m.add(target, toCategory: id)
                        m.selectedCategory = id
                        m.pane = .categories
                    }
                }
            }
        }
    }
}

/// What has no category, most used first, each with a menu to give it one.
/// The choices gather in the draft, so one review saves them all.
struct UnsortedList: View {
    @EnvironmentObject var m: ControlCenter
    let items: [JSON]
    @State private var limit = 15
    @State private var naming: JSON?
    @State private var name = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(items.prefix(limit), id: \.["target"]) { t in
                let ref = targetRef(t["target"])
                HStack {
                    TargetView(target: ref).lineLimit(1)
                    Spacer()
                    Text(humanDuration(t["secs"].int ?? 0)).monospacedDigit().foregroundStyle(.secondary)
                    menu(ref, picked: m.category(listing: ref))
                        .frame(width: 170, alignment: .trailing)
                }
            }
            if items.count > limit {
                Button("Show \(min(25, items.count - limit)) more") { limit += 25 }.buttonStyle(.link)
            }
        }
        .alert("New category", isPresented: Binding(get: { naming != nil }, set: { if !$0 { naming = nil } }),
               presenting: naming) { target in
            TextField("Name", text: $name)
            Button("Cancel", role: .cancel) {}
            Button("Create") {
                let name = name.trimmingCharacters(in: .whitespaces)
                if !name.isEmpty { m.sort(target, into: m.addCategory(name: name, template: nil, open: false)) }
            }
        }
    }

    private func menu(_ target: JSON, picked: String?) -> some View {
        Menu(picked.map(m.categoryName) ?? "Add to…") {
            ForEach(m.categoryIds, id: \.self) { id in
                Toggle(m.categoryName(id), isOn: Binding(get: { picked == id }, set: { m.sort(target, into: $0 ? id : nil) }))
            }
            Divider()
            Button("New category…") {
                name = ""
                naming = target
            }
        }
        .fixedSize()
    }
}
