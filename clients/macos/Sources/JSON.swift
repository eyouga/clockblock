// A JSON value as the daemon sends it, editable in place. The control
// center edits bundles as JSON so fields it has no editor for (custom
// escalation steps, overuse) survive a save untouched.

import Foundation

enum JSON: Hashable {
    case null
    case bool(Bool)
    /// Kept as NSNumber so integers go back as integers (serde refuses
    /// `10.0` for an integer field).
    case number(NSNumber)
    case string(String)
    case array([JSON])
    case object([String: JSON])

    init(_ any: Any?) {
        switch any {
        case nil, is NSNull:
            self = .null
        case let s as String:
            self = .string(s)
        case let n as NSNumber:
            self = CFGetTypeID(n) == CFBooleanGetTypeID() ? .bool(n.boolValue) : .number(n)
        case let a as [Any]:
            self = .array(a.map { JSON($0) })
        case let o as [String: Any]:
            self = .object(o.mapValues { JSON($0) })
        default:
            self = .null
        }
    }

    /// For JSONSerialization.
    var any: Any {
        switch self {
        case .null: return NSNull()
        case .bool(let b): return b
        case .number(let n): return n
        case .string(let s): return s
        case .array(let a): return a.map { $0.any }
        case .object(let o): return o.mapValues { $0.any }
        }
    }

    /// Setting `.null` removes the key.
    subscript(key: String) -> JSON {
        get {
            if case .object(let o) = self { return o[key] ?? .null }
            return .null
        }
        set {
            var o: [String: JSON] = [:]
            if case .object(let x) = self { o = x }
            if newValue == .null { o.removeValue(forKey: key) } else { o[key] = newValue }
            self = .object(o)
        }
    }

    subscript(index: Int) -> JSON {
        get {
            if case .array(let a) = self, a.indices.contains(index) { return a[index] }
            return .null
        }
        set {
            if case .array(var a) = self, a.indices.contains(index) {
                a[index] = newValue
                self = .array(a)
            }
        }
    }

    var string: String? { if case .string(let s) = self { return s }; return nil }
    var int: Int? { if case .number(let n) = self { return n.intValue }; return nil }
    var bool: Bool? { if case .bool(let b) = self { return b }; return nil }
    var isNull: Bool { self == .null }
    var array: [JSON] {
        get { if case .array(let a) = self { return a }; return [] }
        set { self = .array(newValue) }
    }
    var keys: [String] {
        if case .object(let o) = self { return o.keys.sorted() }
        return []
    }

    static func int(_ i: Int) -> JSON { .number(NSNumber(value: i)) }

    /// Indented text, keys sorted (history view).
    var pretty: String {
        guard !isNull,
              let data = try? JSONSerialization.data(
                withJSONObject: any, options: [.prettyPrinted, .sortedKeys, .fragmentsAllowed]),
              let s = String(data: data, encoding: .utf8) else { return "—" }
        return s
    }
}

extension JSON: ExpressibleByStringLiteral, ExpressibleByBooleanLiteral,
    ExpressibleByIntegerLiteral, ExpressibleByArrayLiteral, ExpressibleByDictionaryLiteral {
    init(stringLiteral v: String) { self = .string(v) }
    init(booleanLiteral v: Bool) { self = .bool(v) }
    init(integerLiteral v: Int) { self = .int(v) }
    init(arrayLiteral v: JSON...) { self = .array(v) }
    init(dictionaryLiteral v: (String, JSON)...) {
        self = .object(Dictionary(v, uniquingKeysWith: { _, b in b }))
    }
}

/// 10 for "10 videos", a limit that counts them (ADR 0047); nil for a time.
func videosOf(_ limit: String?) -> Int? {
    guard let words = limit?.split(separator: " "), words.count == 2, ["video", "videos"].contains(words[1]) else { return nil }
    return Int(words[0])
}

// MARK: durations ("1h30m", as model/src/duration_text.rs)

func parseDuration(_ text: String) -> Int? {
    let s = text.trimmingCharacters(in: .whitespaces).lowercased()
    if s.isEmpty { return nil }
    if let n = Int(s) { return n }
    var total = 0, number = "", sawUnit = false
    for c in s {
        if c.isNumber { number.append(c); continue }
        guard let n = Int(number) else { return nil }
        switch c {
        case "d": total += n * 86400
        case "h": total += n * 3600
        case "m": total += n * 60
        case "s": total += n
        default: return nil
        }
        number = ""
        sawUnit = true
    }
    return number.isEmpty && sawUnit ? total : nil
}

func durationText(_ secs: Int) -> String {
    if secs == 0 { return "0s" }
    var out = "", left = secs
    for (unit, size) in [("h", 3600), ("m", 60), ("s", 1)] where left >= size {
        out += "\(left / size)\(unit)"
        left %= size
    }
    return out
}

/// "1 h 05 min", "12 min", "40 s": for people.
/// Time left, rounded up to the minute: a fresh 2 min test reads "2 min".
func leftText(_ secs: Int) -> String {
    humanDuration(secs >= 60 ? (secs + 59) / 60 * 60 : secs)
}

func humanDuration(_ secs: Int) -> String {
    let h = secs / 3600, m = secs % 3600 / 60
    if h > 0 { return m > 0 ? String(format: "%d h %02d min", h, m) : "\(h) h" }
    if m > 0 { return "\(m) min" }
    return "\(secs) s"
}
