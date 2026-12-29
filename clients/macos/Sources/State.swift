// The desired state sent by the daemon, and the matching rules adapters
// apply (core/src/ports.rs `DesiredState::level_for`, `bypassed`).

import Foundation

enum Level: Equatable {
    case allow
    case warn
    case friction(seconds: Int, kind: String)
    case block

    init(json: Any?) {
        if let s = json as? String {
            switch s {
            case "warn": self = .warn
            case "block": self = .block
            default: self = .allow
            }
        } else if let o = json as? [String: Any], let f = o["friction"] as? [String: Any] {
            let kind = f["kind"] as? String ?? "confirm"
            let ms = f["ms"] as? Int ?? 0
            self = .friction(seconds: kind == "delay" ? ms / 1000 : 0, kind: kind)
        } else {
            self = .allow
        }
    }

    var label: String {
        switch self {
        case .allow: return "allowed"
        case .warn: return "warning"
        case .friction(_, "type_phrase"): return "pause: a sentence"
        case .friction(_, "scan"): return "pause: a code"
        case .friction(let s, _): return s > 0 ? "pause \(s)s" : "pause"
        case .block: return "blocked"
        }
    }
}

struct DesiredState {
    var epoch: Int = 0
    var version: Int = 0
    var defaultLevel: Level = .allow
    var apps: [String: Level] = [:]
    var bypassAll = false
    var bypassApps: Set<String> = []
    var bypassUntilMs: Int?

    init() {}

    init(json: [String: Any]) {
        epoch = json["epoch"] as? Int ?? 0
        version = json["version"] as? Int ?? 0
        defaultLevel = Level(json: json["default"])
        for e in json["entries"] as? [[String: Any]] ?? [] {
            guard let t = e["target"] as? [String: Any], t["kind"] as? String == "app",
                  let id = t["platform_id"] as? String else { continue }
            apps[id.lowercased()] = Level(json: e["level"])
        }
        if let b = json["bypass"] as? [String: Any] {
            bypassUntilMs = (b["until"] as? [String: Any])?["wall"] as? Int
            if let targets = b["targets"] as? [[String: Any]] {
                for t in targets where t["kind"] as? String == "app" {
                    if let id = t["platform_id"] as? String { bypassApps.insert(id.lowercased()) }
                }
            } else {
                bypassAll = true
            }
        }
    }

    func isNewer(than other: DesiredState) -> Bool {
        epoch != other.epoch || version > other.version
    }

    func level(forApp id: String) -> Level {
        let key = id.lowercased()
        if bypassAll || bypassApps.contains(key) { return .allow }
        return apps[key] ?? defaultLevel
    }
}
