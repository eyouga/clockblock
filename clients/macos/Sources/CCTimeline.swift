// Control center: the timeline of a day (ADR 0043), and what is kept of it.

import AppKit
import Charts
import SwiftUI

/// The days of the core are numbered from 1970, whatever the time zone.
private let dayCalendar: Calendar = {
    var c = Calendar(identifier: .gregorian)
    c.timeZone = TimeZone(identifier: "UTC") ?? .gmt
    return c
}()

private func dateOf(day: Int) -> Date { Date(timeIntervalSince1970: Double(day) * 86_400) }
private func dayOf(date: Date) -> Int { Int((date.timeIntervalSince1970 / 86_400).rounded(.down)) }

private func time(_ ms: JSON) -> Date { Date(timeIntervalSince1970: Double(ms.int ?? 0) / 1000) }
private func clock(_ ms: JSON) -> String { time(ms).formatted(date: .omitted, time: .shortened) }

private func sourceTitle(_ source: String) -> String {
    ["macos": "This Mac", "zen": "Zen", "firefox": "Firefox"][source] ?? source.capitalized
}

/// How long something is kept.
private let lengths = [("off", "Nothing"), ("30d", "30 days"), ("90d", "90 days"), ("1y", "A year"),
                       ("2y", "2 years"), ("5y", "5 years"), ("forever", "For ever")]

/// Without input for this long is away (ADR 0055).
private let awayAfter = [(60, "1 minute"), (180, "3 minutes"), (300, "5 minutes"), (600, "10 minutes"),
                         (900, "15 minutes"), (1800, "30 minutes"), (3600, "An hour")]

private func reasonText(_ reason: JSON) -> String {
    ["no_input": "no input", "locked": "locked", "screen_off": "screen off"][reason.string ?? ""] ?? "?"
}

private func lengthText(_ keep: String) -> String { lengths.first { $0.0 == keep }?.1 ?? keep }

private func deviceName(_ d: JSON) -> String {
    d["id"].string == "this" ? "This Mac" : d["name"].string ?? "?"
}

/// Whose timeline and Screen Time, once there are several devices.
struct DevicePicker: View {
    @EnvironmentObject var m: ControlCenter
    let devices: [JSON]

    var body: some View {
        if devices.count > 1 {
            Picker("Device", selection: $m.timelineDevice) {
                Text("All devices").tag("all")
                ForEach(devices, id: \.self) { Text(deviceName($0)).tag($0["id"].string ?? "") }
            }
            .labelsHidden().fixedSize()
        }
    }
}

/// Time of each device, when several have some.
struct PerDevice: View {
    let devices: [JSON]
    /// Each moment once.
    let together: Int

    var body: some View {
        let used = devices.filter { ($0["secs"].int ?? 0) > 0 }
        if used.count > 1 {
            let twice = used.reduce(0) { $0 + ($1["secs"].int ?? 0) } - together
            Text((used.map { "\(deviceName($0)) \(humanDuration($0["secs"].int ?? 0))" }
                  + (twice >= 60 ? ["\(humanDuration(twice)) at the same time"] : [])).joined(separator: " · "))
                .font(.callout).foregroundStyle(.secondary)
        }
    }
}

struct TimelineView: View {
    @EnvironmentObject var m: ControlCenter
    @State private var opened: Set<String> = []
    @State private var deleting: DeleteOffer?
    @State private var titlesAllowed = WindowTitle.allowed

    /// Told apart by eye next to each other; the rest is grey.
    private static let palette: [Color] = [.blue, .orange, .green, .pink, .purple, .teal, .yellow, .brown]

    var body: some View {
        let t = m.timeline
        // A browser is left out where its sites say more.
        let blocks = t["blocks"].array.filter { $0["covered"].bool != true }
        let colors = colorsOf(blocks)
        let rows = (blocks + t["away"].array).sorted { ($0["start_ms"].int ?? 0) > ($1["start_ms"].int ?? 0) }
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                header(t)
                if m.sharing["asks"].bool == true { SharingQuestion() }
                if m.timelineSettings["titles"].bool == true && !titlesAllowed {
                    callout("macwindow.badge.plus", .blue,
                            "Window titles are not recorded: macOS asks for the Accessibility permission first. Websites have theirs from the browser extension.",
                            action: "Allow…") { WindowTitle.askPermission() }
                }
                if m.timelineSettings["keep"].string == "off" {
                    callout("pause.circle", .orange, "The timeline is off: nothing new is recorded, for Screen Time neither.",
                            action: "Settings") { m.pane = .settings }
                }
                if blocks.isEmpty {
                    Text((t["short_blocks"].int ?? 0) > 0 ? "Only short visits that day." : "Nothing recorded that day.")
                        .foregroundStyle(.secondary)
                } else {
                    lanes(t, blocks, colors)
                    if m.timelineDevice == "all" { PerDevice(devices: t["devices"].array, together: t["secs"].int ?? 0) }
                }
                shortVisits(t)
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(rows, id: \.self) { b in
                        if b["reason"].string == nil {
                            row(t, b, colors[b["target"]] ?? .gray)
                        } else {
                            awayRow(b)
                        }
                        Divider()
                    }
                }
            }
            .padding(24)
        }
        .onAppear { m.openTimeline() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            titlesAllowed = WindowTitle.allowed
        }
        .deleteDialog($deleting)
    }

    // MARK: devices

    private func device(_ t: JSON, _ b: JSON) -> JSON {
        t["devices"].array.first { $0["id"] == b["device"] } ?? .null
    }

    // MARK: header

    private func header(_ t: JSON) -> some View {
        let today = t["today"].int ?? 0
        let day = t["day"].int ?? today
        let first = min(t["first_day"].int ?? today, today)
        return HStack(alignment: .center) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title(day, today)).font(.largeTitle.bold())
                Text("\(humanDuration(t["secs"].int ?? 0)) with something in front").foregroundStyle(.secondary)
            }
            Spacer()
            DevicePicker(devices: t["devices"].array)
            // Not before there is a day: it would stay on the first one it may show.
            if !t.isNull {
                DatePicker("", selection: Binding(get: { dateOf(day: day) }, set: { show(dayOf(date: $0), today) }),
                           in: dateOf(day: min(first, day))...dateOf(day: today), displayedComponents: .date)
                    .labelsHidden()
                    .environment(\.calendar, dayCalendar)
                    .environment(\.timeZone, dayCalendar.timeZone)
            }
            Button { show(day - 1, today) } label: { Image(systemName: "chevron.left") }.disabled(day <= first)
            Button { show(day + 1, today) } label: { Image(systemName: "chevron.right") }.disabled(day >= today)
            Button("Today") { m.timelineDay = nil }.disabled(day == today)
            Menu {
                Button("Delete this day…") {
                    let whose = t["devices"].array.first { $0["id"].string == m.timelineDevice }.map { " on \(deviceName($0))" }
                    deleting = DeleteOffer(title: "Delete the timeline of this day\(whose ?? "")?",
                                           params: ["day": day, "device": m.timelineDevice])
                }
                Button("What is kept…") { m.pane = .settings }
            } label: { Image(systemName: "ellipsis.circle") }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
        }
    }

    private func show(_ day: Int, _ today: Int) { m.timelineDay = day >= today ? nil : day }

    private func title(_ day: Int, _ today: Int) -> String {
        if day == today { return "Today" }
        if day == today - 1 { return "Yesterday" }
        var style = Date.FormatStyle(date: .omitted, time: .omitted).weekday(.wide).day().month(.wide)
        style.timeZone = dayCalendar.timeZone
        return dateOf(day: day).formatted(style)
    }

    // MARK: the day at a glance

    /// The most used get one, in the order they came up: a colour then
    /// doesn't move when one app's time overtakes another's.
    private func colorsOf(_ blocks: [JSON]) -> [JSON: Color] {
        var secs: [JSON: Int] = [:]
        var order: [JSON] = []
        for b in blocks {
            if secs[b["target"]] == nil { order.append(b["target"]) }
            secs[b["target"], default: 0] += b["secs"].int ?? 0
        }
        let top = Set(secs.sorted { ($0.value, name($1.key)) > ($1.value, name($0.key)) }
            .prefix(Self.palette.count).map(\.key))
        return Dictionary(uniqueKeysWithValues: zip(order.filter(top.contains), Self.palette))
    }

    private func name(_ target: JSON) -> String {
        target["host"].string ?? AppCatalog.shared.name(target["platform_id"].string ?? "")
    }

    private func lanes(_ t: JSON, _ blocks: [JSON], _ colors: [JSON: Color]) -> some View {
        let hour = 3600.0
        let from = blocks.compactMap { $0["start_ms"].int }.min() ?? 0
        let to = blocks.compactMap { $0["end_ms"].int }.max() ?? 0
        let start = Date(timeIntervalSince1970: (Double(from) / 1000 / hour).rounded(.down) * hour)
        let end = Date(timeIntervalSince1970: (Double(to) / 1000 / hour).rounded(.up) * hour)
        // This Mac first, as in the picker; one lane for each source.
        let order = t["devices"].array.flatMap { d in
            blocks.filter { $0["device"] == d["id"] }.map { lane(t, $0) }
        }
        let lanes = order.enumerated().filter { order.firstIndex(of: $1) == $0 }.map(\.element)
        return Chart(Array(blocks.enumerated()), id: \.offset) { _, b in
            RectangleMark(xStart: .value("From", time(b["start_ms"])), xEnd: .value("To", time(b["end_ms"])),
                          y: .value("Where", lane(t, b)), height: .fixed(26))
                .foregroundStyle(colors[b["target"]] ?? .gray.opacity(0.5))
                .accessibilityLabel(name(b["target"]))
                .accessibilityValue("\(clock(b["start_ms"])) to \(clock(b["end_ms"]))")
        }
        .chartXScale(domain: start...end)
        .chartYScale(domain: lanes)
        .chartXAxis { AxisMarks(values: .automatic(desiredCount: 10)) { _ in AxisGridLine(); AxisValueLabel(format: .dateTime.hour().minute()) } }
        .frame(height: CGFloat(lanes.count) * 44 + 24)
    }

    private func lane(_ t: JSON, _ b: JSON) -> String {
        let source = b["source"].string ?? ""
        if b["device"].string == "this" { return sourceTitle(source) }
        let name = deviceName(device(t, b))
        return ["macos", "android"].contains(source) ? name : "\(name): \(sourceTitle(source))"
    }

    @ViewBuilder private func shortVisits(_ t: JSON) -> some View {
        let n = t["short_blocks"].int ?? 0
        if m.timelineShort || n > 0 {
            Toggle(isOn: $m.timelineShort) {
                Text(m.timelineShort ? "Visits under a minute too"
                     : "Visits under a minute too (\(n), \(humanDuration(t["short_secs"].int ?? 0)) in all)")
            }
            .toggleStyle(.checkbox)
        }
    }

    // MARK: one block

    /// Nobody was there, and why that is known.
    private func awayRow(_ b: JSON) -> some View {
        HStack(spacing: 12) {
            Text("\(clock(b["start_ms"])) – \(clock(b["end_ms"]))").monospacedDigit().frame(width: 110, alignment: .leading)
            Text("Away: \(reasonText(b["reason"]))")
            Spacer()
            Text(humanDuration(b["secs"].int ?? 0)).monospacedDigit()
        }
        .font(.callout).foregroundStyle(.secondary)
        .padding(.vertical, 5)
    }

    private func row(_ t: JSON, _ b: JSON, _ color: Color) -> some View {
        let id = "\(b["device"].string ?? "")\(b["source"].string ?? "")\(b["start_ms"].int ?? 0)"
        let lines = b["lines"].array
        let open = opened.contains(id)
        return HStack(alignment: .top, spacing: 12) {
            Text("\(clock(b["start_ms"])) – \(clock(b["end_ms"]))")
                .monospacedDigit().foregroundStyle(.secondary).frame(width: 110, alignment: .leading)
            Circle().fill(color).frame(width: 9, height: 9).padding(.top, 5)
            VStack(alignment: .leading, spacing: 4) {
                TargetView(target: targetRef(b["target"]))
                ForEach(Array((open ? lines : Array(lines.prefix(1))).enumerated()), id: \.offset) { _, l in
                    HStack(alignment: .firstTextBaseline) {
                        VStack(alignment: .leading, spacing: 0) {
                            Text(l["title"].string ?? l["url"].string ?? "").lineLimit(open ? 3 : 1)
                            if open, l["title"].string != nil, let u = l["url"].string {
                                Text(u).font(.caption).lineLimit(1).truncationMode(.middle)
                            }
                        }
                        .textSelection(.enabled)
                        Spacer()
                        if open { Text(humanDuration(l["secs"].int ?? 0)).monospacedDigit() }
                    }
                    .font(.callout).foregroundStyle(.secondary)
                }
                if open, let more = b["more"].int, more > 0 {
                    Text("and \(more) more").font(.caption).foregroundStyle(.secondary)
                }
                if lines.count > 1 {
                    Button(open ? "Less" : "\(lines.count - 1 + (b["more"].int ?? 0)) more") {
                        if open { opened.remove(id) } else { opened.insert(id) }
                    }
                    .buttonStyle(.link).font(.caption)
                }
            }
            Spacer()
            if m.timelineDevice == "all", t["devices"].array.count > 1 {
                Text(deviceName(device(t, b))).font(.callout).foregroundStyle(.secondary)
            }
            Text(humanDuration(b["secs"].int ?? 0)).monospacedDigit()
            Menu {
                Button("Delete this…") {
                    deleting = DeleteOffer(title: "Delete this from the timeline?",
                                           params: ["from_ms": b["start_ms"].int ?? 0, "to_ms": b["end_ms"].int ?? 0,
                                                    "target": b["target"].any, "device": b["device"].string ?? "this"])
                }
                Button("Delete \(name(b["target"])) from every day…") {
                    deleting = DeleteOffer(title: "Delete \(name(b["target"])) from the whole timeline?",
                                           params: ["target": b["target"].any])
                }
            } label: { Image(systemName: "ellipsis.circle") }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
        }
        .padding(.vertical, 8)
    }
}

// MARK: deleting

struct DeleteOffer {
    let title: String
    let params: [String: Any]
}

extension View {
    /// Asks before deleting from the timeline: there is no way back.
    func deleteDialog(_ offer: Binding<DeleteOffer?>) -> some View { modifier(DeleteDialog(offer: offer)) }
}

private struct DeleteDialog: ViewModifier {
    @EnvironmentObject var m: ControlCenter
    @Binding var offer: DeleteOffer?

    func body(content: Content) -> some View {
        content.confirmationDialog(offer?.title ?? "", isPresented: Binding(get: { offer != nil }, set: { if !$0 { offer = nil } }),
                                   presenting: offer) { o in
            Button("Delete", role: .destructive) { m.deleteTimeline(o.params) }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text((m.historyElsewhere ? "It is deleted on the server and on your other devices too, on each when it next syncs. " : "")
                 + "This can't be undone. Screen Time goes down with it. Budgets stay as they are.")
        }
    }
}

// MARK: what is kept

struct TimelineSection: View {
    @EnvironmentObject var m: ControlCenter
    @State private var deleting: DeleteOffer?
    @State private var titlesAllowed = WindowTitle.allowed

    var body: some View {
        let s = m.timelineSettings
        let keep = s["keep"].string ?? "1y"
        Section {
            Picker("Keep on this Mac", selection: Binding(get: { keep }, set: { m.configureTimeline(["keep": $0]) })) {
                ForEach(lengths, id: \.0) { Text($0.1).tag($0.0) }
                if !lengths.contains(where: { $0.0 == keep }) { Text(keep).tag(keep) }
            }
            Toggle("Titles and page addresses", isOn: Binding(get: { s["titles"].bool == true },
                                                              set: { m.configureTimeline(["titles": $0]) }))
                .disabled(keep == "off")
            if s["titles"].bool == true && !titlesAllowed {
                LabeledContent("Window titles need the Accessibility permission") {
                    Button("Allow…") { WindowTitle.askPermission() }
                }
            }
            let away = s["away_after_secs"].int ?? 180
            Picker("Away without input for", selection: Binding(get: { away }, set: { m.configureTimeline(["away_after_secs": $0]) })) {
                ForEach(awayAfter, id: \.0) { Text($0.1).tag($0.0) }
                if !awayAfter.contains(where: { $0.0 == away }) { Text(humanDuration(away)).tag(away) }
            }
            .help("For the timeline and Screen Time, past days too. Budgets always take three minutes.")
            if let n = s["deletes"]["stretches"].int, let at = s["deletes"]["at_ms"].int {
                Label("\(n) older entries are deleted on \(dateText(ms: at)). Choose a longer time to keep them.",
                      systemImage: "hourglass").foregroundStyle(.orange)
            }
            HStack {
                Button("Delete titles and addresses…") {
                    deleting = DeleteOffer(title: "Delete every title and address?", params: ["all": true, "titles_only": true])
                }
                Button("Delete the timeline…") {
                    deleting = DeleteOffer(title: "Delete the whole timeline?", params: ["all": true])
                }
            }
            .disabled((s["stretches"].int ?? 0) == 0)
        } header: {
            Text("Timeline")
        } footer: {
            Text("What was in front, from when to when. \(m.historyElsewhere ? "Also what your other devices did, while they share it." : "It stays on this Mac.") Private windows give the site, but no title or address. Also when nobody was there: locked, screen off or without input. How long without input is away changes past days too, but not budgets, which take three minutes. Screen Time is worked out from it: with nothing kept, there is none.")
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .onAppear { m.refreshTimelineSettings() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            titlesAllowed = WindowTitle.allowed
        }
        .deleteDialog($deleting)
    }
}

// MARK: shared between devices

/// Asked once for the whole account, before anything is sent.
private struct SharingQuestion: View {
    @EnvironmentObject var m: ControlCenter
    @State private var titles = true

    var body: some View {
        let s = m.sharing
        let longest = s["max_detail"].string ?? "forever"
        VStack(alignment: .leading, spacing: 10) {
            Label("Show all your devices in one timeline?", systemImage: "rectangle.connected.to.line.below")
                .font(.headline)
            Text("Each of your devices would send its timeline to your server, what is recorded already too, and show what the others did, also offline. That is which app or website was in front, and from when to when.")
            Text("The server keeps it \(longest == "forever" ? "for ever" : "for up to: \(lengthText(longest).lowercased())"), each device as long as its own settings say. Whoever runs the server can read it. So can anyone who opens one of your devices: the phone would show what you did on this Mac. You can delete it or stop at any time.")
                .foregroundStyle(.secondary)
            if s["titles_allowed"].bool == true {
                Toggle("With window titles and page addresses", isOn: $titles)
            } else {
                Text("Titles and page addresses stay on each device: the server doesn't take them.").foregroundStyle(.secondary)
            }
            HStack {
                Button(m.sharingBusy ? "Sending…" : "Share between my devices") { m.configureSharing(["titles": titles]) }
                    .buttonStyle(.borderedProminent)
                Button("Keep it on each device") { m.configureSharing(["detail": "off"]) }
            }
            .disabled(m.sharingBusy)
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(14)
        .background(RoundedRectangle(cornerRadius: 10).fill(Color.blue.opacity(0.08)))
    }
}

/// What the server keeps of all devices; nothing without a server.
struct SharingSection: View {
    @EnvironmentObject var m: ControlCenter

    var body: some View {
        let s = m.sharing
        if s["supported"].bool == true || s["outdated"].bool == true {
            Section {
                if s["outdated"].bool == true {
                    Text("Your server is too old for this: each device keeps its own timeline until it is updated.")
                        .foregroundStyle(.secondary)
                } else if s["max_detail"].string == "off" {
                    Text("Whoever runs your server turned this off: each device keeps its own timeline.")
                        .foregroundStyle(.secondary)
                } else if s["asks"].bool == true {
                    SharingQuestion()
                } else {
                    choices(s)
                }
                if let e = s["last_error"].string { Text(e).foregroundStyle(.red) }
            } header: {
                Text("Timeline of all your devices")
            } footer: {
                Text(s["asks"].bool == true ? "" : "For your whole account. Whoever runs the server can read what it keeps.")
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    @ViewBuilder private func choices(_ s: JSON) -> some View {
        let keep = s["detail"].string ?? "off"
        let known = lengths.contains { $0.0 == keep }
        Picker("Keep on the server", selection: Binding(get: { keep }, set: { m.configureSharing(["detail": $0]) })) {
            ForEach(lengths, id: \.0) { Text($0.0 == "off" ? "Nothing: don't share" : $0.1).tag($0.0) }
            if !known { Text(keep).tag(keep) }
        }
        .disabled(m.sharingBusy)
        if let longest = s["max_detail"].string, longest != "forever" {
            Text("Your server keeps no more than: \(lengthText(longest).lowercased()).").foregroundStyle(.secondary)
        }
        if s["titles_allowed"].bool == true {
            Toggle("Send titles and page addresses", isOn: Binding(get: { s["titles"].bool == true },
                                                                   set: { m.configureSharing(["titles": $0]) }))
                .disabled(keep == "off" || m.sharingBusy)
        }
        if let at = s["shortens_at_ms"].int {
            Label("The server deletes what is older on \(dateText(ms: at)). Choose a longer time to keep it.",
                  systemImage: "hourglass").foregroundStyle(.orange)
        }
        if !s["devices"].array.isEmpty {
            LabeledContent("Other devices", value: s["devices"].array.compactMap { $0["name"].string }.joined(separator: ", "))
        }
    }
}

/// Sites whose address keeps what follows "?" (ADR 0043): which video.
struct FullAddressSection: View {
    @EnvironmentObject var m: ControlCenter
    @State private var adding = false

    var body: some View {
        let sites = m.timelineSettings["full_addresses"].array.compactMap(\.string)
        Section {
            ForEach(sites, id: \.self) { site in
                HStack {
                    Label(site, systemImage: "globe")
                    Spacer()
                    Button { save(sites.filter { $0 != site }) } label: {
                        Image(systemName: "minus.circle.fill").foregroundStyle(.secondary)
                    }
                    .buttonStyle(.borderless)
                    .help("Remove")
                }
            }
            Button { adding = true } label: { Label("Website…", systemImage: "plus") }
                .buttonStyle(.borderless)
                .popover(isPresented: $adding) {
                    WebsiteField { site in
                        save(sites + [site])
                        adding = false
                    }
                }
        } header: {
            Text("Timeline: whole addresses")
        } footer: {
            Text("Addresses lose what follows “?”, except on these sites. With youtube.com here, the timeline knows which video it was, not only its title. Searches and login links are often there too, so add only sites where it helps.")
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .disabled(m.timelineSettings["titles"].bool != true)
    }

    private func save(_ sites: [String]) { m.configureTimeline(["full_addresses": sites]) }
}
