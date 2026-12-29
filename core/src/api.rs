//! The core's methods, shared by every front end: the desktop daemon serves
//! them as JSON-RPC over its socket ([ADR 0029](../../docs/adr/0029-local-ipc-json-rpc.md)),
//! the Android app calls them in process through the FFI crate
//! ([ADR 0033](../../docs/adr/0033-android-app.md)). Parameters and results
//! are JSON values, so both speak exactly the same language.
//!
//! Transport details stay outside: the version handshake (`ipc.hello`) and
//! subscriptions (`state.subscribe`) belong to the socket.

use serde_json::{Value, json};

use crate::engine::{
    ActivityReport, Deletion, Engine, EngineError, Notice, TimelineChange, Whose, code_of,
};
use crate::ports::Target;
use crate::presets;
use crate::store::ItemKind;
use clockblock_model::duration_text;
use clockblock_model::history::Keep;
use clockblock_model::level::Level;
use clockblock_model::rules::TargetRef;

/// Error codes: JSON-RPC's own, then clockblock's.
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL: i64 = -32603;
    /// The request was understood but refused (bad bundle, short reason…).
    pub const REFUSED: i64 = 1;
    pub const NOT_FOUND: i64 = 2;
    pub const VERSION: i64 = 3;
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApiError {
    pub code: i64,
    pub message: String,
}

impl ApiError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

impl From<EngineError> for ApiError {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::Bundle(m)
            | EngineError::Bypass(m)
            | EngineError::Test(m)
            | EngineError::Progress(m)
            | EngineError::Pause(m)
            | EngineError::Timeline(m) => ApiError::new(codes::REFUSED, m),
            EngineError::NotFound(m) => ApiError::new(codes::NOT_FOUND, m),
            EngineError::Dev(m) => ApiError::new(codes::REFUSED, m),
            EngineError::Store(e) => ApiError::new(codes::INTERNAL, e.to_string()),
        }
    }
}

/// Something listeners should hear about: `state.changed` (params: the new
/// desired state), `notice` (budget warnings, applied changes, bypass) or
/// `rules.changed`.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub method: &'static str,
    pub params: Value,
}

impl Event {
    pub(crate) fn state(engine: &Engine) -> Self {
        Event {
            method: "state.changed",
            params: to_json(engine.desired_state()),
        }
    }

    pub(crate) fn notice(n: &Notice) -> Self {
        Event {
            method: "notice",
            params: to_json(n),
        }
    }

    pub(crate) fn rules_changed() -> Self {
        Event {
            method: "rules.changed",
            params: json!({}),
        }
    }
}

/// A method's result and the events it caused.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub result: Value,
    pub events: Vec<Event>,
}

impl Reply {
    pub(crate) fn just(result: Value) -> Self {
        Reply {
            result,
            events: Vec::new(),
        }
    }
}

fn to_json<T: serde::Serialize + ?Sized>(v: &T) -> Value {
    serde_json::to_value(v).expect("api types always serialize")
}

fn bad(e: serde_json::Error) -> ApiError {
    ApiError::new(codes::INVALID_PARAMS, e.to_string())
}

/// A parameter that may be left out, but not be of another type: a mistyped
/// limit must not read as "no limit".
/// `device`: `all`, `this` or another one's id.
fn whose(params: &Value, default: Whose) -> Result<Whose, ApiError> {
    match optional(params, "device", |v| v.as_str().map(str::to_owned))? {
        None => Ok(default),
        Some(w) => w
            .parse()
            .map_err(|e| ApiError::new(codes::INVALID_PARAMS, format!("device: {e}"))),
    }
}

fn optional<T>(
    params: &Value,
    name: &str,
    read: impl Fn(&Value) -> Option<T>,
) -> Result<Option<T>, ApiError> {
    match &params[name] {
        Value::Null => Ok(None),
        v => read(v)
            .map(Some)
            .ok_or_else(|| ApiError::new(codes::INVALID_PARAMS, format!("{name}: wrong type"))),
    }
}

/// A bundle given as `text` (YAML or JSON) or as a `bundle` object.
fn bundle_text(params: &Value) -> Result<String, ApiError> {
    if let Some(t) = params["text"].as_str() {
        return Ok(t.to_owned());
    }
    match &params["bundle"] {
        b @ Value::Object(_) => Ok(b.to_string()), // JSON is YAML
        _ => Err(ApiError::new(
            codes::INVALID_PARAMS,
            "missing text or bundle",
        )),
    }
}

/// Advances time (call about once a second); returns what changed.
pub fn tick(engine: &mut Engine) -> Result<Vec<Event>, ApiError> {
    let out = engine.tick()?;
    let mut events = Vec::new();
    if out.state_changed {
        events.push(Event::state(engine));
    }
    events.extend(out.notices.iter().map(Event::notice));
    Ok(events)
}

/// Runs one method. Unknown methods give `METHOD_NOT_FOUND`.
pub fn call(engine: &mut Engine, method: &str, params: &Value) -> Result<Reply, ApiError> {
    let reply = match method {
        "activity.report" => {
            let r: ActivityReport = serde_json::from_value(params.clone()).map_err(bad)?;
            let changed = engine.report_activity(r)?;
            Reply {
                result: json!({
                    "state_changed": changed,
                    "titles": engine.wants_titles(),
                    "full_addresses": engine.full_addresses(),
                    "windows_of": engine.wants_windows(),
                }),
                events: if changed {
                    vec![Event::state(engine)]
                } else {
                    Vec::new()
                },
            }
        }
        // Results of other apps (ADR 0046). `progress.ask` and
        // `progress.report` are for the apps; the others for the user.
        "progress.ask" => {
            let text = |k: &str| params[k].as_str().unwrap_or_default().to_owned();
            let (source, name, unit) = (text("source"), text("name"), text("unit"));
            let token = engine.progress_ask(&source, &name, &unit)?;
            Reply {
                result: json!({ "token": token }),
                events: vec![Event::notice(&Notice::ProgressAsked { source, name, unit })],
            }
        }
        "progress.report" => {
            let text = |k: &str| params[k].as_str().unwrap_or_default();
            let ids: Vec<String> = match &params["ids"] {
                Value::Null => Vec::new(),
                v => serde_json::from_value(v.clone()).map_err(bad)?,
            };
            let r = engine.progress_report(text("source"), text("token"), &ids)?;
            Reply::just(to_json(&r))
        }
        "progress.list" => Reply::just(to_json(&engine.progress_apps()?)),
        "progress.approve" => {
            let source = params["source"].as_str().unwrap_or_default();
            Reply::just(to_json(&engine.progress_approve(source)?))
        }
        "progress.remove" => {
            engine.progress_remove(params["source"].as_str().unwrap_or_default())?;
            Reply::just(json!({}))
        }
        "state.get" => Reply::just(to_json(engine.desired_state())),
        "state.level" => {
            let t: Target = serde_json::from_value(params["target"].clone()).map_err(bad)?;
            let s = engine.desired_state();
            Reply::just(json!({
                "level": s.level_for(&t),
                "bypassed": s.bypassed(&t),
                "version": s.version,
            }))
        }
        "status" => Reply::just(to_json(&engine.status())),
        "explain" => {
            let t: Target = serde_json::from_value(params["target"].clone()).map_err(bad)?;
            Reply::just(to_json(&engine.explain(&t)))
        }
        "bundle.apply" => {
            let text = bundle_text(params)?;
            let before = engine.desired_state().version;
            let report = engine.apply_bundle(&text)?;
            let mut events = Vec::new();
            if engine.desired_state().version != before {
                events.push(Event::state(engine));
            }
            events.push(Event::rules_changed());
            Reply {
                result: to_json(&report),
                events,
            }
        }
        "bundle.preview" => Reply::just(to_json(&engine.preview_bundle(&bundle_text(params)?)?)),
        "bundle.export" => Reply::just(json!({ "text": engine.export_bundle() })),
        "bundle.get" => {
            let desired = engine.desired_bundle_value()?;
            Reply::just(json!({ "current": engine.bundle_value(), "desired": desired }))
        }
        // Every version, so a category copied from an older one still names
        // it; pickers offer only those not `superseded`.
        "presets.list" => {
            let latest = presets::latest();
            Reply::just(Value::Array(
                presets::all()
                    .iter()
                    .map(|t| {
                        let mut v = to_json(t);
                        if !latest.iter().any(|l| std::ptr::eq(*l, t)) {
                            v["superseded"] = json!(true);
                        }
                        v
                    })
                    .collect(),
            ))
        }
        "presets.suggest" => {
            // `{targets: [{app} | {domain}]}`: rule targets or matchers as
            // the user adds them; categories are ignored.
            let refs: Vec<TargetRef> =
                serde_json::from_value(params["targets"].clone()).map_err(bad)?;
            let targets: Vec<Target> = refs
                .iter()
                .filter_map(|r| match r {
                    TargetRef::App(a) => Some(Target::app(a.trim())),
                    TargetRef::Domain(d) => Some(Target::domain(d)),
                    TargetRef::Category(_) => None,
                })
                .collect();
            Reply::just(to_json(&presets::suggest(&targets)))
        }
        "history.list" => {
            let limit = params["limit"].as_u64().unwrap_or(100).min(1000) as u32;
            let item = match (params["kind"].as_str(), params["id"].as_str()) {
                (Some(k), Some(id)) => Some((
                    serde_json::from_value::<ItemKind>(json!(k)).map_err(bad)?,
                    id.to_owned(),
                )),
                _ => None,
            };
            let rows = engine.history(item.as_ref().map(|(k, id)| (*k, id.as_str())), limit)?;
            Reply::just(to_json(&rows))
        }
        "screentime.get" => {
            let today = engine.today();
            let day = |k: &str, default: i32| {
                params[k]
                    .as_i64()
                    .map_or(default, |d| d.clamp(0, i64::from(today) + 1) as i32)
            };
            let to = day("to", today);
            let from = match params["days"].as_i64() {
                Some(n) => to - (n.clamp(1, 367) as i32) + 1,
                None => day("from", to),
            };
            let from = from.min(to).max(to - 366);
            let whose = whose(params, Whose::This)?;
            Reply::just(to_json(&engine.screen_time(from, to, whose)?))
        }
        "timeline.get" => {
            let today = engine.today();
            let day = params["day"]
                .as_i64()
                .map_or(today, |d| d.clamp(0, i64::from(today) + 1) as i32);
            let min_secs = params["min_secs"].as_u64().unwrap_or(0);
            let whose = whose(params, Whose::This)?;
            Reply::just(to_json(&engine.timeline(day, min_secs, whose)?))
        }
        "timeline.settings" => Reply::just(to_json(&engine.timeline_settings()?)),
        "timeline.configure" => {
            let keep = match &params["keep"] {
                Value::Null => None,
                k => Some(serde_json::from_value::<Keep>(k.clone()).map_err(bad)?),
            };
            let full_addresses = match &params["full_addresses"] {
                Value::Null => None,
                f => Some(serde_json::from_value(f.clone()).map_err(bad)?),
            };
            engine.set_timeline(TimelineChange {
                keep,
                titles: optional(params, "titles", Value::as_bool)?,
                full_addresses,
                away_after_secs: optional(params, "away_after_secs", Value::as_u64)?,
            })?;
            Reply::just(to_json(&engine.timeline_settings()?))
        }
        // `{day}`, `{from_ms, to_ms}` and `{target}` narrow it down;
        // everything needs `{all: true}`.
        "timeline.delete" => {
            let day = optional(params, "day", Value::as_i64)?;
            let mut what = Deletion {
                whose: whose(params, Whose::All)?,
                from_ms: optional(params, "from_ms", Value::as_i64)?,
                to_ms: optional(params, "to_ms", Value::as_i64)?,
                target: match &params["target"] {
                    Value::Null => None,
                    t => Some(serde_json::from_value(t.clone()).map_err(bad)?),
                },
                titles_only: optional(params, "titles_only", Value::as_bool)?.unwrap_or(false),
            };
            if let Some(d) = day {
                let d = i32::try_from(d)
                    .ok()
                    .filter(|d| *d < i32::MAX)
                    .ok_or_else(|| ApiError::new(codes::INVALID_PARAMS, "day: a day number"))?;
                what.from_ms = Some(engine.day_start_ms(d));
                what.to_ms = Some(engine.day_start_ms(d + 1));
            }
            let narrowed = what.from_ms.or(what.to_ms).is_some() || what.target.is_some();
            if !narrowed && params["all"] != json!(true) {
                return Err(ApiError::new(
                    codes::INVALID_PARAMS,
                    "what to delete: a day, from_ms and to_ms, a target, or all: true",
                ));
            }
            Reply::just(json!({ "deleted": engine.delete_timeline(&what)? }))
        }
        // The account's choice and the server are in `crate::sync::call`.
        "history.status" => Reply::just(to_json(&engine.history_status()?)),
        "pending.list" => Reply::just(to_json(&engine.pending()?)),
        // Enrollment and syncing reach the server: `crate::sync::call`.
        "sync.status" => Reply::just(to_json(&engine.sync_status()?)),
        "sync.leave" => {
            engine.leave_sync()?;
            Reply {
                result: json!({ "left": true }),
                events: vec![Event::rules_changed()],
            }
        }
        "pending.cancel" => {
            let id = params["id"]
                .as_i64()
                .ok_or_else(|| ApiError::new(codes::INVALID_PARAMS, "missing id"))?;
            engine.cancel_pending(id)?;
            Reply {
                result: json!({ "cancelled": id }),
                events: vec![Event::rules_changed()],
            }
        }
        "bypass.start" => {
            let reason = params["reason"].as_str().unwrap_or("");
            let duration = match params["duration"].as_str() {
                Some(d) => Some(
                    duration_text::parse(d).map_err(|e| ApiError::new(codes::INVALID_PARAMS, e))?,
                ),
                None => None,
            };
            let targets: Option<Vec<Target>> = match params.get("targets") {
                Some(t) if !t.is_null() => Some(serde_json::from_value(t.clone()).map_err(bad)?),
                _ => None,
            };
            let info = engine.start_bypass(reason, duration, targets)?;
            Reply {
                result: to_json(&info),
                events: vec![
                    Event::state(engine),
                    Event {
                        method: "notice",
                        params: json!({ "kind": "bypass_started", "until_ms": info.until_ms }),
                    },
                ],
            }
        }
        "pause.pass" => {
            let t: Target = serde_json::from_value(params["target"].clone()).map_err(bad)?;
            let info = engine.pass_pause(&t, params["answer"].as_str())?;
            // With the state: the app is shown again before the event is.
            let mut result = to_json(&info);
            result["state"] = to_json(engine.desired_state());
            Reply {
                result,
                events: vec![Event::state(engine)],
            }
        }
        // `{target}`: "Not now" at its pause.
        "pause.leave" => {
            let t: Target = serde_json::from_value(params["target"].clone()).map_err(bad)?;
            Reply::just(json!({ "turned_back": engine.turn_back(&t)? }))
        }
        "pause.code" => {
            let text = params["text"].as_str().unwrap_or("");
            Reply::just(json!({ "code": code_of(text)? }))
        }
        "bypass.end" => {
            let ended = engine.end_bypass()?;
            Reply {
                result: json!({ "ended": ended }),
                events: if ended {
                    vec![Event::state(engine)]
                } else {
                    Vec::new()
                },
            }
        }
        "test.start" => {
            let targets: Vec<Target> =
                serde_json::from_value(params["targets"].clone()).map_err(bad)?;
            let level: Level = match params.get("level") {
                Some(l) if !l.is_null() => serde_json::from_value(l.clone()).map_err(bad)?,
                _ => Level::Block,
            };
            let duration = match params["duration"].as_str() {
                Some(d) => Some(
                    duration_text::parse(d).map_err(|e| ApiError::new(codes::INVALID_PARAMS, e))?,
                ),
                None => None,
            };
            let info = engine.start_test(targets, level, duration)?;
            Reply {
                result: to_json(&info),
                events: vec![Event::state(engine)],
            }
        }
        "test.end" => {
            let ended = engine.end_test()?;
            Reply {
                result: json!({ "ended": ended }),
                events: if ended {
                    vec![Event::state(engine)]
                } else {
                    Vec::new()
                },
            }
        }
        "dev.get" => Reply::just(json!({
            "available": crate::engine::DEV_MODE_AVAILABLE,
            "on": engine.dev_mode(),
        })),
        "dev.set" => {
            let on = params["on"]
                .as_bool()
                .ok_or_else(|| ApiError::new(codes::INVALID_PARAMS, "on: true or false"))?;
            engine.set_dev_mode(on)?;
            Reply {
                result: json!({ "available": true, "on": engine.dev_mode() }),
                events: vec![Event::rules_changed()],
            }
        }
        "pending.apply" => {
            let id = params["id"]
                .as_i64()
                .ok_or_else(|| ApiError::new(codes::INVALID_PARAMS, "id: a pending change"))?;
            let before = engine.desired_state().version;
            let summary = engine.apply_pending_now(id)?;
            let mut events = Vec::new();
            if engine.desired_state().version != before {
                events.push(Event::state(engine));
            }
            events.push(Event::rules_changed());
            Reply {
                result: json!({ "applied": summary }),
                events,
            }
        }
        "usage.reset" => {
            let before = engine.desired_state().version;
            let reset = engine.reset_usage(params["rule"].as_str())?;
            Reply {
                result: json!({ "reset": reset }),
                events: if engine.desired_state().version != before {
                    vec![Event::state(engine)]
                } else {
                    Vec::new()
                },
            }
        }
        "audit.list" => {
            let limit = params["limit"].as_u64().unwrap_or(30).min(1000) as u32;
            let rows = engine.audit_log(limit)?;
            Reply::just(Value::Array(
                rows.into_iter()
                    .map(|(at, kind, detail)| {
                        json!({
                            "at_ms": at,
                            "kind": kind,
                            "detail": serde_json::from_str::<Value>(&detail).unwrap_or(Value::Null),
                        })
                    })
                    .collect(),
            ))
        }
        _ => {
            return Err(ApiError::new(
                codes::METHOD_NOT_FOUND,
                format!("unknown method {method}"),
            ));
        }
    };
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use clockblock_model::time::{Clock, FakeClock, UnixMillis};

    use clockblock_model::ids::LineageId;

    use super::*;
    use crate::engine::EngineConfig;
    use crate::store::Store;

    fn engine() -> (Arc<FakeClock>, Engine) {
        let clock = Arc::new(FakeClock::new(UnixMillis(1_797_238_800_000)));
        let c: Arc<dyn Clock> = clock.clone();
        let store = Store::in_memory().unwrap();
        let e = Engine::open(store, c, Box::new(|_| 0), EngineConfig::default()).unwrap();
        (clock, e)
    }

    #[test]
    fn the_timeline_through_the_api() {
        let (clock, mut e) = engine();
        let mut ask = |method: &str, params: Value| call(&mut e, method, &params);
        let report = json!({ "source": "zen", "kind": "browser", "state": "active",
            "targets": [ { "kind": "domain", "host": "example.org", "title": "Hello",
                           "url": "https://example.org/a?b" } ] });
        for _ in 0..4 {
            let r = ask("activity.report", report.clone()).unwrap();
            assert_eq!(r.result["titles"], true);
            clock.advance(Duration::from_secs(5));
        }
        ask("activity.report", report).unwrap();
        let day = ask("timeline.get", json!({ "min_secs": 1 }))
            .unwrap()
            .result;
        assert_eq!(
            day["blocks"],
            json!([ { "device": "this", "source": "zen", "target": { "kind": "domain", "host": "example.org" },
                "start_ms": 1_797_238_800_000_i64, "end_ms": 1_797_238_820_000_i64,
                "secs": 20, "covered": false, "more": 0,
                "lines": [ { "title": "Hello", "url": "https://example.org/a", "secs": 20 } ] } ])
        );
        assert_eq!(day["devices"][0]["id"], "this");
        let all = ask("timeline.get", json!({ "device": "all" })).unwrap();
        assert_eq!(all.result["secs"], 20);
        let nobody = json!({ "device": LineageId::random().0 });
        let r = ask("timeline.get", nobody).unwrap_err();
        assert_eq!(r.code, codes::NOT_FOUND);
        let shared = ask("history.status", json!({})).unwrap().result;
        assert_eq!(
            (&shared["supported"], &shared["asks"]),
            (&json!(false), &json!(false))
        );
        let s = ask("timeline.settings", json!({})).unwrap().result;
        assert_eq!((&s["keep"], &s["titles"]), (&json!("1y"), &json!(true)));
        let s = ask(
            "timeline.configure",
            json!({ "keep": "2y", "titles": false }),
        )
        .unwrap()
        .result;
        assert_eq!((&s["keep"], &s["titles"]), (&json!("2y"), &json!(false)));
        let s = ask(
            "timeline.configure",
            json!({ "full_addresses": ["youtube.com"] }),
        )
        .unwrap()
        .result;
        assert_eq!(s["full_addresses"], json!(["youtube.com"]));
        assert_eq!(s["keep"], "2y");
        let slip = ask("timeline.configure", json!({ "full_addresses": ["you"] }));
        assert_eq!(slip.unwrap_err().code, codes::REFUSED);
        // Deleting says what, and never more than was meant.
        for wrong in [
            json!({}),
            json!({ "titles_only": true }),
            json!({ "day": "today" }),
            json!({ "from_ms": "0", "to_ms": 5 }),
            json!({ "target": "example.org" }),
            json!({ "day": 1, "titles_only": "yes" }),
            json!({ "day": 1, "device": "mine" }),
        ] {
            let r = ask("timeline.delete", wrong.clone());
            assert_eq!(r.unwrap_err().code, codes::INVALID_PARAMS, "{wrong}");
        }
        assert!(ask("timeline.configure", json!({ "keep": "soon" })).is_err());
        let far = json!({ "to": i64::MAX, "days": 7, "device": "all" });
        let st = ask("screentime.get", far).unwrap().result;
        assert_eq!(st["days"].as_array().unwrap().len(), 7);
        assert_eq!(st["devices"][0]["id"], "this");
        assert!(ask("screentime.get", json!({ "device": "you" })).is_err());
        let yesterday = json!({ "day": day["day"].as_i64().unwrap() - 1 });
        let gone = ask("timeline.delete", yesterday).unwrap().result;
        assert_eq!(gone["deleted"], 0);
        let gone = ask("timeline.delete", json!({ "all": true }))
            .unwrap()
            .result;
        assert_eq!(gone["deleted"], 1);
    }

    #[test]
    fn time_away_through_the_api() {
        let (clock, mut e) = engine();
        let mut ask = |method: &str, params: Value| call(&mut e, method, &params);
        let mail = json!({ "kind": "app", "platform_id": "mail" });
        let helper = |more: Value| {
            let mut r = json!({ "source": "macos", "kind": "app", "state": "active",
                                "targets": [mail] });
            for (k, v) in more.as_object().unwrap() {
                r[k] = v.clone();
            }
            r
        };
        let r = ask("activity.report", helper(json!({ "idle_ms": 0 }))).unwrap();
        assert_eq!(r.result["windows_of"], json!([]));
        // A video beside it: where are the browser's windows?
        let zen = json!({ "source": "zen", "kind": "browser", "state": "active", "idle_ms": 0,
            "playing": [ { "kind": "domain", "host": "video.org", "active": true,
                           "window": { "x": 500, "y": 0, "w": 500, "h": 800 } } ] });
        let r = ask("activity.report", zen.clone()).unwrap();
        let wanted = r.result["windows_of"].as_array().unwrap().clone();
        assert!(!wanted.is_empty());
        let screens = json!({ "displays": [ { "x": 0, "y": 0, "w": 1000, "h": 800 } ],
            "windows": [ { "x": 0, "y": 0, "w": 500, "h": 800 },
                         { "x": 500, "y": 0, "w": 500, "h": 800, "app": wanted[0] } ] });
        let seen = helper(json!({ "idle_ms": 0, "screens": screens }));
        for _ in 0..5 {
            ask("activity.report", seen.clone()).unwrap();
            ask("activity.report", zen.clone()).unwrap();
            clock.advance(Duration::from_secs(5));
        }
        let gone = helper(json!({ "state": "afk", "idle_ms": 5000, "away": "locked" }));
        for _ in 0..5 {
            ask("activity.report", gone.clone()).unwrap();
            clock.advance(Duration::from_secs(5));
        }
        ask("activity.report", helper(json!({ "idle_ms": 0 }))).unwrap();
        let day = ask("timeline.get", json!({ "min_secs": 1 }))
            .unwrap()
            .result;
        let blocks: Vec<_> = day["blocks"].as_array().unwrap().iter().collect();
        assert_eq!(blocks.len(), 2, "{day}");
        assert!(blocks.iter().all(|b| b["secs"] == 25));
        assert_eq!(
            day["away"],
            json!([ { "device": "this", "reason": "locked", "secs": 25,
                "start_ms": 1_797_238_825_001_i64, "end_ms": 1_797_238_850_000_i64 } ])
        );
        let s = ask("timeline.configure", json!({ "away_after_secs": 600 }));
        assert_eq!(s.unwrap().result["away_after_secs"], 600);
        for wrong in [json!(5), json!("10m"), json!(-1)] {
            let r = ask("timeline.configure", json!({ "away_after_secs": wrong }));
            assert!(r.is_err());
        }
    }
}
