//! The core's methods, shared by every front end: the desktop daemon serves
//! them as JSON-RPC over its socket ([ADR 0029](../../docs/adr/0029-local-ipc-json-rpc.md)),
//! the Android app calls them in process through the FFI crate
//! ([ADR 0033](../../docs/adr/0033-android-app.md)). Parameters and results
//! are JSON values, so both speak exactly the same language.
//!
//! Transport details stay outside: the version handshake (`ipc.hello`) and
//! subscriptions (`state.subscribe`) belong to the socket.

use serde_json::{Value, json};

use crate::engine::{ActivityReport, Engine, EngineError, Notice};
use crate::ports::Target;
use crate::presets;
use crate::store::ItemKind;
use clockblock_model::duration_text;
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
            EngineError::Bundle(m) | EngineError::Bypass(m) | EngineError::Test(m) => {
                ApiError::new(codes::REFUSED, m)
            }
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
    fn just(result: Value) -> Self {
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
                result: json!({ "state_changed": changed }),
                events: if changed {
                    vec![Event::state(engine)]
                } else {
                    Vec::new()
                },
            }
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
            let day = |k: &str, default: i32| params[k].as_i64().map_or(default, |d| d as i32);
            let to = day("to", today);
            let from = match params["days"].as_i64() {
                Some(n) => to - (n.clamp(1, 367) as i32) + 1,
                None => day("from", to),
            };
            let from = from.min(to).max(to - 366);
            Reply::just(to_json(&engine.screen_time(from, to)?))
        }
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
